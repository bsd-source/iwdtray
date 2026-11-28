//! The window's settings from `iwdtray.conf`: `[window size]`,
//! `[window theme]`, and `[dark theme colors]` / `[light theme colors]`.

use iwdtray_common::config::{self, Config};

use crate::style::{self, Palette, Rgb};

const THEME: &str = "window theme";
const SIZE: &str = "window size";
const DARK_COLORS: &str = "dark theme colors";
const LIGHT_COLORS: &str = "light theme colors";

/// Room for the four fixed-width action buttons; also the default width.
const MIN_WIDTH: i32 = 390;
/// Ends the Nearby list just above its fourth row's bottom rule, so the
/// action bar's top border takes that rule's place; also the default.
const MIN_HEIGHT: i32 = 546;
/// The default height before the action buttons grew; files written then
/// (the shipped `/etc/iwdtray/iwdtray.conf` among them) still say it, so it
/// is raised to [`MIN_HEIGHT`] without a warning.
const OLD_DEFAULT_HEIGHT: i32 = 539;

/// The Custom style for one kind: the default style's colours (Midnight's
/// or Light's) with any colours its group sets. The shipped `iwdtray.conf`
/// lists every colour at its default, for users to change.
fn read_custom(config: &Config, dark: bool) -> Palette {
    let group = custom_group(dark);
    let mut p = style::default_palette(dark);
    config.warn_unknown(group, &p.named().map(|(key, _, _)| key));
    for (key, _, color) in p.named() {
        let Some(value) = config.string(group, key) else {
            continue;
        };
        match gtk::gdk::RGBA::parse(&value) {
            Ok(c) => *color = Rgb::from(c),
            Err(_) => {
                eprintln!("iwdtray.conf: [{group}] {key} = {value} is not a colour; ignoring it");
            }
        }
    }
    p
}

pub struct WindowConfig {
    pub width: i32,
    pub height: i32,
    pub dark: bool,
    /// The style picked for each kind, by [`style::kind`]: indexes into
    /// [`style::LIGHT_STYLES`] and [`style::DARK_STYLES`].
    style: [usize; 2],
    /// The Custom colours for each kind, by [`style::kind`].
    custom: [Palette; 2],
}

impl WindowConfig {
    pub fn load() -> Self {
        Self::from_config(&Config::load())
    }

    fn from_config(config: &Config) -> Self {
        config.warn_unknown(THEME, &["theme", "dark-style", "light-style"]);
        config.warn_unknown(SIZE, &["width", "height"]);
        let dark = match config.string(THEME, "theme").as_deref() {
            None | Some("dark") => true,
            Some("light") => false,
            Some(other) => {
                eprintln!("iwdtray.conf: [{THEME}] theme = {other} should be dark or light");
                true
            }
        };
        let style = |key: &str, dark: bool| match config.string(THEME, key) {
            None => 0,
            Some(id) => style::find(dark, &id).unwrap_or_else(|| {
                let known: Vec<&str> = style::styles(dark).iter().map(|s| s.id).collect();
                eprintln!(
                    "iwdtray.conf: [{THEME}] {key} = {id} should be one of {}",
                    known.join(", ")
                );
                0
            }),
        };
        let size = |key: &str, min: i32| match config.string(SIZE, key) {
            None => min,
            Some(v) => match v.parse::<i32>() {
                Ok(n) if n >= min => n,
                Ok(OLD_DEFAULT_HEIGHT) if key == "height" => min,
                _ => {
                    eprintln!(
                        "iwdtray.conf: [{SIZE}] {key} = {v} should be a number of pixels, at least {min}"
                    );
                    min
                }
            },
        };
        Self {
            width: size("width", MIN_WIDTH),
            height: size("height", MIN_HEIGHT),
            dark,
            style: [false, true].map(|dark| style(style_key(dark), dark)),
            custom: [false, true].map(|dark| read_custom(config, dark)),
        }
    }

    /// The colours of the style at `index` among the dark or light ones;
    /// `None` for the None style, which uses the desktop's colours.
    pub fn palette(&self, dark: bool, index: usize) -> Option<Palette> {
        style::resolve(dark, index, self.custom(dark))
    }

    /// The style picked for the dark or light kind.
    pub fn style(&self, dark: bool) -> usize {
        self.style[style::kind(dark)]
    }

    /// The Custom style's colours from the file.
    pub fn custom(&self, dark: bool) -> Palette {
        self.custom[style::kind(dark)]
    }

    /// The palette for the saved settings, for the passphrase prompt.
    pub fn current_palette(&self) -> Option<Palette> {
        self.palette(self.dark, self.style(self.dark))
    }
}

/// The group holding the Custom colours for the dark or light kind.
fn custom_group(dark: bool) -> &'static str {
    [LIGHT_COLORS, DARK_COLORS][style::kind(dark)]
}

/// The setting naming the style picked for the dark or light kind.
fn style_key(dark: bool) -> &'static str {
    ["light-style", "dark-style"][style::kind(dark)]
}

fn save(key: &str, value: &str) {
    if let Err(e) = config::save_user(THEME, key, value) {
        eprintln!("Cannot save the {key} choice: {e}");
    }
}

/// Saves the kind picked with the sun/moon button in the user's file.
pub fn save_theme(dark: bool) {
    save("theme", if dark { "dark" } else { "light" });
}

/// Saves what Save in the Custom colours window changed, in one write, or
/// none if nothing did: `style` if it isn't the style picked before, and
/// each colour of `after` that differs from `before` (as `#rrggbb` in
/// `[dark theme colors]` or `[light theme colors]`). Colours left alone
/// stay as the file had them, so ones it never set keep following the
/// system-wide file.
pub fn save_custom(dark: bool, style: Option<usize>, before: &Palette, after: &Palette) {
    let changes = custom_changes(dark, style, before, after);
    if changes.is_empty() {
        return;
    }
    let settings: Vec<_> = changes
        .iter()
        .map(|(group, key, value)| (*group, *key, value.as_str()))
        .collect();
    if let Err(e) = config::save_user_all(&settings) {
        eprintln!("Cannot save the custom colours: {e}");
    }
}

/// The `(group, key, value)` settings [`save_custom`] writes.
fn custom_changes(
    dark: bool,
    style: Option<usize>,
    before: &Palette,
    after: &Palette,
) -> Vec<(&'static str, &'static str, String)> {
    let (mut before, mut after) = (*before, *after);
    let id = style.and_then(|i| style::styles(dark).get(i)).map(|s| s.id);
    let style = id.map(|id| (THEME, style_key(dark), id.to_owned()));
    let colors = before
        .named()
        .into_iter()
        .zip(after.named())
        .filter(|((_, _, old), (_, _, new))| old != new)
        .map(|(_, (key, _, new))| (custom_group(dark), key, new.to_string()));
    style.into_iter().chain(colors).collect()
}

/// Saves the dark or light style picked in the style menu.
pub fn save_style(dark: bool, index: usize) {
    if let Some(s) = style::styles(dark).get(index) {
        save(style_key(dark), s.id);
    }
}

#[cfg(test)]
mod tests {
    use iwdtray_common::config::{Config, TEMPLATE};

    use super::{DARK_COLORS, LIGHT_COLORS, WindowConfig};
    use crate::style;

    fn custom_index(dark: bool) -> usize {
        style::find(dark, "custom").unwrap()
    }

    #[test]
    fn colours_and_size_from_the_file_are_used() {
        let c = WindowConfig::from_config(&Config::from_text(
            "[window theme]\ntheme = light\nlight-style = custom\n\
             [window size]\nwidth = 300\nheight = 700\n\
             [light theme colors]\nsignal-dots = orange\nbuttons = not-a-colour\n",
        ));
        assert!(!c.dark);
        // Too narrow is raised to the minimum; taller is fine.
        assert_eq!((c.width, c.height), (390, 700));
        let light = c.current_palette().unwrap();
        assert_eq!(light.neon, style::Rgb(255, 165, 0));
        // A bad colour keeps the default; the dark Custom is untouched.
        assert_eq!(light.action, style::LIGHT.action);
        assert_eq!(c.palette(true, custom_index(true)), Some(style::DARK));
    }

    #[test]
    fn saving_custom_writes_only_what_changed() {
        let before = style::LIGHT;
        let after = style::Palette {
            bg: style::Rgb(255, 255, 255),
            ..before
        };
        assert_eq!(
            super::custom_changes(false, Some(custom_index(false)), &before, &after),
            [
                ("window theme", "light-style", "custom".to_owned()),
                ("light theme colors", "background", "#ffffff".to_owned()),
            ]
        );
        // Custom was already picked and nothing changed: nothing to write.
        assert_eq!(
            super::custom_changes(true, None, &style::DARK, &style::DARK),
            []
        );
    }

    #[test]
    fn the_old_default_height_is_raised_quietly() {
        let c = WindowConfig::from_config(&Config::from_text("[window size]\nheight = 539\n"));
        assert_eq!(c.height, super::MIN_HEIGHT);
    }

    #[test]
    fn styles_are_chosen_by_name() {
        let c = WindowConfig::from_config(&Config::from_text(
            "[window theme]\ntheme = light\ndark-style = amber-terminal\nlight-style = none\n",
        ));
        assert_eq!(c.palette(true, c.style(true)), Some(style::AMBER_TERMINAL));
        assert_eq!(c.palette(false, c.style(false)), None);
        assert_eq!(c.current_palette(), None);
    }

    #[test]
    fn custom_colours_change_only_custom() {
        let c = WindowConfig::from_config(&Config::from_text(
            "[dark theme colors]\nbackground = #010203\n",
        ));
        let mine = c.palette(true, custom_index(true)).unwrap();
        assert_eq!(mine.bg, style::Rgb(1, 2, 3));
        assert_eq!(mine.ink, style::DARK.ink);
        // The named styles keep their own colours.
        assert_eq!(c.palette(true, 0), Some(style::DARK));
        let graphite = style::find(true, "graphite").unwrap();
        assert_eq!(c.palette(true, graphite), Some(style::GRAPHITE));
        assert_eq!(c.palette(false, custom_index(false)), Some(style::LIGHT));
    }

    #[test]
    fn none_uses_the_desktops_colours() {
        let c = WindowConfig::from_config(&Config::from_text(
            "[window theme]\ndark-style = none\n[dark theme colors]\nbackground = #010203\n",
        ));
        assert_eq!(c.style(true), style::find(true, "none").unwrap());
        assert_eq!(c.current_palette(), None);
    }

    #[test]
    fn unknown_styles_and_themes_fall_back_to_the_defaults() {
        // Not options: auto and random were tried and dropped.
        for (theme, dark_pick) in [("purple", "light"), ("auto", "random")] {
            let c = WindowConfig::from_config(&Config::from_text(&format!(
                "[window theme]\ntheme = {theme}\ndark-style = {dark_pick}\nlight-style = nope\n"
            )));
            // None of these is a dark style.
            assert_eq!((c.dark, c.style), (true, [0, 0]));
        }
    }

    #[test]
    fn the_shipped_file_leaves_custom_at_the_defaults() {
        let c = WindowConfig::from_config(&Config::from_text(TEMPLATE));
        assert_eq!(c.palette(true, custom_index(true)), Some(style::DARK));
        assert_eq!(c.palette(false, custom_index(false)), Some(style::LIGHT));
    }

    #[test]
    fn the_shipped_file_lists_every_setting_at_its_default() {
        let config = Config::from_text(TEMPLATE);
        let from_file = WindowConfig::from_config(&config);
        let defaults = WindowConfig::from_config(&Config::from_files(&[]));
        let settings = |c: &WindowConfig| (c.width, c.height, c.dark, c.style);
        assert_eq!(settings(&from_file), settings(&defaults));
        for key in ["theme", "dark-style", "light-style"] {
            assert!(
                config.string("window theme", key).is_some(),
                "[window theme] {key} missing"
            );
        }
        for group in [DARK_COLORS, LIGHT_COLORS] {
            let mut palette = style::DARK;
            for (key, _, _) in palette.named() {
                assert!(
                    config.string(group, key).is_some(),
                    "[{group}] {key} missing"
                );
            }
        }
    }
}
