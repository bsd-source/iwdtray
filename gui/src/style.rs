//! The window's styles (the built-in Dark and Light, and the user's
//! Custom colours for each), turned into GTK CSS colour definitions.

use std::fmt::Write;

use gtk::glib;
use gtk::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl From<gtk::gdk::RGBA> for Rgb {
    /// Drops the alpha: every palette colour is opaque.
    fn from(c: gtk::gdk::RGBA) -> Self {
        // Each channel is clamped to 0..=255 first, so the cast is exact.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Self(byte(c.red()), byte(c.green()), byte(c.blue()))
    }
}

impl From<Rgb> for gtk::gdk::RGBA {
    fn from(Rgb(r, g, b): Rgb) -> Self {
        let channel = |v: u8| f32::from(v) / 255.0;
        Self::new(channel(r), channel(g), channel(b), 1.0)
    }
}

/// As `#rrggbb`, the form CSS and `iwdtray.conf` use.
impl std::fmt::Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Self(r, g, b) = self;
        write!(f, "#{r:02x}{g:02x}{b:02x}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: Rgb,
    pub panel: Rgb,
    pub line: Rgb,
    pub ink: Rgb,
    pub soft: Rgb,
    pub faint: Rgb,
    /// Highlights: the connected row's tint, the selection, focus rings.
    pub ice: Rgb,
    /// Neon orange: status label, warnings, errors.
    pub amber: Rgb,
    /// Live link.
    pub ok: Rgb,
    /// The signal dots.
    pub neon: Rgb,
    /// Action buttons that can be used.
    pub action: Rgb,
    /// Switches that are on.
    pub switch: Rgb,
}

pub const DARK: Palette = Palette {
    bg: Rgb(0x0c, 0x11, 0x18),
    panel: Rgb(0x12, 0x1a, 0x24),
    line: Rgb(0x22, 0x30, 0x42),
    ink: Rgb(0xd7, 0xe1, 0xee),
    soft: Rgb(0x87, 0x98, 0xae),
    faint: Rgb(0x56, 0x67, 0x7e),
    ice: Rgb(0x7f, 0xd3, 0xff),
    amber: Rgb(0xff, 0x5f, 0x1f),
    ok: Rgb(0x5b, 0xe3, 0xa1),
    neon: Rgb(0x39, 0xff, 0x14),
    action: Rgb(0xff, 0x5f, 0x1f),
    switch: Rgb(0xff, 0x5f, 0x1f),
};

impl Palette {
    /// Each colour as (name in iwdtray.conf, name in style.css as `@k_<name>`).
    pub fn named(&mut self) -> [(&'static str, &'static str, &mut Rgb); 12] {
        [
            ("background", "bg", &mut self.bg),
            ("fields", "panel", &mut self.panel),
            ("lines", "line", &mut self.line),
            ("text", "ink", &mut self.ink),
            ("dim-text", "soft", &mut self.soft),
            ("headings", "faint", &mut self.faint),
            ("highlight", "ice", &mut self.ice),
            ("status", "amber", &mut self.amber),
            ("connected-mark", "ok", &mut self.ok),
            ("signal-dots", "neon", &mut self.neon),
            ("buttons", "action", &mut self.action),
            ("switches", "switch", &mut self.switch),
        ]
    }
}

/// Cool paper ground; accents darkened to keep contrast on white.
pub const LIGHT: Palette = Palette {
    bg: Rgb(0xf7, 0xf9, 0xfc),
    panel: Rgb(0xed, 0xf1, 0xf6),
    line: Rgb(0xd6, 0xdd, 0xe7),
    ink: Rgb(0x15, 0x20, 0x2d),
    soft: Rgb(0x4d, 0x5c, 0x70),
    faint: Rgb(0x7a, 0x88, 0x9c),
    ice: Rgb(0x0a, 0x6f, 0xb0),
    amber: Rgb(0xff, 0x5f, 0x1f),
    ok: Rgb(0x0e, 0x8c, 0x56),
    neon: Rgb(0x39, 0xff, 0x14),
    // Orange looked wrong on the paper ground; the light accent blue instead.
    action: Rgb(0x0a, 0x6f, 0xb0),
    switch: Rgb(0x0a, 0x6f, 0xb0),
};

/// A named palette the window's style menu offers.
pub struct Style {
    /// Its name in `iwdtray.conf` (`dark-style = custom`).
    pub id: &'static str,
    /// Its name in the menu.
    pub name: &'static str,
    pub look: Look,
}

/// Where a style's colours come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// A built-in palette.
    Fixed(Palette),
    /// The user's own, from `[dark theme colors]` or `[light theme colors]`.
    Custom,
}

#[cfg(test)]
impl Style {
    /// A fixed style's palette.
    pub fn palette(&self) -> Option<Palette> {
        match self.look {
            Look::Fixed(p) => Some(p),
            Look::Custom => None,
        }
    }
}

/// The user's colours from `iwdtray.conf`; after the default in both.
const CUSTOM: Style = Style {
    id: "custom",
    name: "Custom",
    look: Look::Custom,
};

/// The dark styles; the first is the default.
pub const DARK_STYLES: [Style; 2] = [
    Style {
        id: "dark",
        name: "Dark",
        look: Look::Fixed(DARK),
    },
    CUSTOM,
];

/// The light styles; the first is the default.
pub const LIGHT_STYLES: [Style; 2] = [
    Style {
        id: "light",
        name: "Light",
        look: Look::Fixed(LIGHT),
    },
    CUSTOM,
];

/// Where the dark or light entry is in arrays holding one of each:
/// `[light, dark]`.
pub fn kind(dark: bool) -> usize {
    usize::from(dark)
}

/// The dark or the light styles.
pub fn styles(dark: bool) -> &'static [Style] {
    if dark { &DARK_STYLES } else { &LIGHT_STYLES }
}

/// The default style's colours: Dark or Light. Custom starts from them.
pub fn default_palette(dark: bool) -> Palette {
    if dark { DARK } else { LIGHT }
}

/// The colours of the style at `index` in `styles(dark)` (the default if
/// there is none), with `custom` for Custom.
pub fn resolve(dark: bool, index: usize, custom: Palette) -> Palette {
    let styles = styles(dark);
    match styles.get(index).unwrap_or(&styles[0]).look {
        Look::Fixed(p) => p,
        Look::Custom => custom,
    }
}

/// Where the style called `id` is in `styles(dark)`.
pub fn find(dark: bool, id: &str) -> Option<usize> {
    styles(dark).iter().position(|s| s.id == id)
}

/// Adds the window stylesheet to the display in the given palette. The
/// returned provider can be passed to [`apply`] to switch palettes later.
pub fn install(palette: &Palette, dark: bool) -> gtk::CssProvider {
    let provider = gtk::CssProvider::new();
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    apply(&provider, palette, dark);
    provider
}

/// Loads `palette` into `provider`; `dark` says which kind it is.
pub fn apply(provider: &gtk::CssProvider, palette: &Palette, dark: bool) {
    provider.load_from_string(&css(palette));
    set_color_scheme(dark);
}

/// Makes native controls (switch, entry, scrollbars) follow the palette.
pub fn set_color_scheme(dark: bool) {
    if let Some(settings) = gtk::Settings::default() {
        // GTK 4.20 replaced the prefer-dark flag with a colour scheme setting.
        // It's looked up by name so the window still runs on GTK 4.12.
        let scheme = glib::Type::from_name("GtkInterfaceColorScheme")
            .and_then(glib::EnumClass::with_type)
            .and_then(|class| class.to_value_by_nick(if dark { "dark" } else { "light" }));
        match scheme {
            Some(value) => settings.set_property_from_value("gtk-interface-color-scheme", &value),
            None => settings.set_gtk_application_prefer_dark_theme(dark),
        }
    }
}

/// The full stylesheet: palette colour definitions followed by style.css.
pub fn css(p: &Palette) -> String {
    let mut p = *p;
    let mut out = String::new();
    for (_, name, c) in p.named() {
        let _ = writeln!(out, "@define-color k_{name} {c};");
    }
    out.push_str(include_str!("style.css"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast ratio between two colours, 1 to 21.
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let lum = |c: Rgb| {
            let lin = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.039_28 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
        };
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The lower of a colour's contrast with the background and the fields.
    fn worst(p: &Palette, c: Rgb) -> f64 {
        contrast(c, p.bg).min(contrast(c, p.panel))
    }

    #[test]
    fn colours_convert_both_ways_and_print_as_hex() {
        let c = Rgb(0x0a, 0x6f, 0xb0);
        assert_eq!(c.to_string(), "#0a6fb0");
        assert_eq!(Rgb::from(gtk::gdk::RGBA::from(c)), c);
    }

    #[test]
    fn styles_resolve_to_their_colours() {
        let mine = Rgb(1, 2, 3);
        let custom = Palette { bg: mine, ..DARK };
        assert_eq!(resolve(true, find(true, "dark").unwrap(), custom), DARK);
        let custom_index = find(true, "custom").unwrap();
        assert_eq!(resolve(true, custom_index, custom).bg, mine);
        // Out of range is the default.
        assert_eq!(resolve(false, 99, custom), LIGHT);
        assert_eq!(default_palette(true), DARK);
    }

    #[test]
    fn style_ids_are_unique_and_the_defaults_come_first() {
        for dark in [true, false] {
            let styles = styles(dark);
            for (i, s) in styles.iter().enumerate() {
                assert_eq!(find(dark, s.id), Some(i), "{} is listed twice", s.id);
            }
        }
        assert_eq!(DARK_STYLES[0].palette(), Some(DARK));
        assert_eq!(LIGHT_STYLES[0].palette(), Some(LIGHT));
        // Custom comes last in both.
        for dark in [true, false] {
            assert_eq!(find(dark, "custom"), Some(styles(dark).len() - 1));
        }
        assert_eq!(find(true, "no-such-style"), None);
    }

    #[test]
    fn every_style_keeps_text_readable() {
        for s in DARK_STYLES.iter().chain(&LIGHT_STYLES) {
            let Some(p) = &s.palette() else { continue };
            assert!(worst(p, p.ink) >= 7.0, "{}: text", s.id);
            assert!(worst(p, p.soft) >= 4.5, "{}: dim text", s.id);
        }
    }

    #[test]
    fn css_defines_every_colour_it_uses() {
        let css = css(&DARK);
        let mut palette = DARK;
        for (_, name, _) in palette.named() {
            assert!(css.contains(&format!("@define-color k_{name} ")), "{name}");
        }
        for used in css.match_indices("@k_").map(|(i, _)| &css[i + 1..]) {
            let name: String = used
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            assert!(
                css.contains(&format!("@define-color {name} ")),
                "{name} is used but not defined"
            );
        }
    }
}
