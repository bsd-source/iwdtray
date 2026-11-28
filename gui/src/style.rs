//! The window's styles (named palettes for dark and light, plus Custom and
//! None), turned into GTK CSS colour definitions.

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
    /// Its name in `iwdtray.conf` (`dark-style = graphite`).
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
    /// The desktop's GTK theme.
    Desktop,
}

#[cfg(test)]
impl Style {
    /// A fixed style's palette.
    pub fn palette(&self) -> Option<Palette> {
        match self.look {
            Look::Fixed(p) => Some(p),
            Look::Custom | Look::Desktop => None,
        }
    }
}

/// The user's colours from `iwdtray.conf`; second to last in both.
const CUSTOM: Style = Style {
    id: "custom",
    name: "Custom",
    look: Look::Custom,
};

/// The desktop's colours, last in both lists.
const NONE: Style = Style {
    id: "none",
    name: "None",
    look: Look::Desktop,
};

/// Neutral greys with calmer accents.
pub const GRAPHITE: Palette = Palette {
    bg: Rgb(0x17, 0x18, 0x1a),
    panel: Rgb(0x1f, 0x21, 0x24),
    line: Rgb(0x30, 0x33, 0x38),
    ink: Rgb(0xe3, 0xe4, 0xe6),
    soft: Rgb(0xa3, 0xa7, 0xae),
    faint: Rgb(0x6f, 0x74, 0x7c),
    ice: Rgb(0x8a, 0xb4, 0xf8),
    amber: Rgb(0xf0, 0xa3, 0x5e),
    ok: Rgb(0x7f, 0xc7, 0x9c),
    neon: Rgb(0x8f, 0xd6, 0x94),
    action: Rgb(0x8a, 0xb4, 0xf8),
    switch: Rgb(0x8a, 0xb4, 0xf8),
};

/// A monochrome amber screen.
pub const AMBER_TERMINAL: Palette = Palette {
    bg: Rgb(0x0b, 0x08, 0x00),
    panel: Rgb(0x14, 0x0f, 0x03),
    line: Rgb(0x3d, 0x2d, 0x0a),
    ink: Rgb(0xff, 0xb0, 0x00),
    soft: Rgb(0xd9, 0x9a, 0x1e),
    faint: Rgb(0xa1, 0x7a, 0x2a),
    ice: Rgb(0xff, 0xc9, 0x4a),
    amber: Rgb(0xff, 0x7a, 0x1a),
    ok: Rgb(0xff, 0xd3, 0x6b),
    neon: Rgb(0xff, 0xb0, 0x00),
    action: Rgb(0xff, 0xb0, 0x00),
    switch: Rgb(0xff, 0xb0, 0x00),
};

/// Deep greens.
pub const FOREST: Palette = Palette {
    bg: Rgb(0x0d, 0x15, 0x10),
    panel: Rgb(0x13, 0x1d, 0x16),
    line: Rgb(0x23, 0x33, 0x2a),
    ink: Rgb(0xdc, 0xe8, 0xde),
    soft: Rgb(0x93, 0xa8, 0x97),
    faint: Rgb(0x5f, 0x75, 0x64),
    ice: Rgb(0x8f, 0xd4, 0xa8),
    amber: Rgb(0xf0, 0xb4, 0x5a),
    ok: Rgb(0x7f, 0xe0, 0xa0),
    neon: Rgb(0x9b, 0xe3, 0x6b),
    action: Rgb(0x7f, 0xd1, 0x9b),
    switch: Rgb(0x7f, 0xd1, 0x9b),
};

/// Deep sea blues and teals.
pub const OCEAN: Palette = Palette {
    bg: Rgb(0x0a, 0x14, 0x19),
    panel: Rgb(0x0f, 0x1c, 0x23),
    line: Rgb(0x1d, 0x33, 0x40),
    ink: Rgb(0xd6, 0xe7, 0xee),
    soft: Rgb(0x8f, 0xa9, 0xb6),
    faint: Rgb(0x5a, 0x74, 0x82),
    ice: Rgb(0x6f, 0xd0, 0xe8),
    amber: Rgb(0xff, 0x9e, 0x64),
    ok: Rgb(0x5f, 0xe0, 0xc0),
    neon: Rgb(0x4f, 0xe3, 0xd0),
    action: Rgb(0x4f, 0xc3, 0xe0),
    switch: Rgb(0x4f, 0xc3, 0xe0),
};

/// Dusky purples.
pub const PLUM: Palette = Palette {
    bg: Rgb(0x14, 0x0f, 0x19),
    panel: Rgb(0x1b, 0x14, 0x22),
    line: Rgb(0x2e, 0x23, 0x38),
    ink: Rgb(0xe6, 0xdc, 0xee),
    soft: Rgb(0xa8, 0x98, 0xb6),
    faint: Rgb(0x74, 0x65, 0x7f),
    ice: Rgb(0xc9, 0xa6, 0xff),
    amber: Rgb(0xff, 0x8f, 0xa3),
    ok: Rgb(0x8e, 0xe0, 0xb0),
    neon: Rgb(0xd5, 0x8c, 0xff),
    action: Rgb(0xc7, 0x92, 0xea),
    switch: Rgb(0xc7, 0x92, 0xea),
};

/// Warm browns with glowing orange.
pub const EMBER: Palette = Palette {
    bg: Rgb(0x17, 0x0e, 0x0b),
    panel: Rgb(0x1f, 0x14, 0x10),
    line: Rgb(0x36, 0x24, 0x1c),
    ink: Rgb(0xf0, 0xe0, 0xd6),
    soft: Rgb(0xb5, 0x9a, 0x8a),
    faint: Rgb(0x80, 0x66, 0x56),
    ice: Rgb(0xff, 0xb3, 0x8a),
    amber: Rgb(0xff, 0x6b, 0x4a),
    ok: Rgb(0xa8, 0xd9, 0x77),
    neon: Rgb(0xff, 0xa2, 0x4d),
    action: Rgb(0xff, 0x8a, 0x5c),
    switch: Rgb(0xff, 0x8a, 0x5c),
};

/// Inky blue with bright blue accents.
pub const COBALT: Palette = Palette {
    bg: Rgb(0x0b, 0x0f, 0x1f),
    panel: Rgb(0x11, 0x17, 0x2b),
    line: Rgb(0x21, 0x2b, 0x4a),
    ink: Rgb(0xdd, 0xe3, 0xf5),
    soft: Rgb(0x95, 0xa0, 0xc4),
    faint: Rgb(0x61, 0x6c, 0x90),
    ice: Rgb(0x8f, 0xa8, 0xff),
    amber: Rgb(0xff, 0xb0, 0x54),
    ok: Rgb(0x6f, 0xe0, 0xa8),
    neon: Rgb(0x7c, 0x9c, 0xff),
    action: Rgb(0x7c, 0x9c, 0xff),
    switch: Rgb(0x7c, 0x9c, 0xff),
};

/// Near-black red with rosy accents.
pub const CRIMSON: Palette = Palette {
    bg: Rgb(0x17, 0x0a, 0x0d),
    panel: Rgb(0x1f, 0x0f, 0x13),
    line: Rgb(0x3a, 0x1c, 0x23),
    ink: Rgb(0xf2, 0xdd, 0xe1),
    soft: Rgb(0xc0, 0x94, 0x9d),
    faint: Rgb(0x8a, 0x5f, 0x68),
    ice: Rgb(0xff, 0x9a, 0xac),
    amber: Rgb(0xff, 0xb3, 0x47),
    ok: Rgb(0x8f, 0xd9, 0x8f),
    neon: Rgb(0xff, 0x4d, 0x6d),
    action: Rgb(0xff, 0x6b, 0x81),
    switch: Rgb(0xff, 0x6b, 0x81),
};

/// Dark olive with yellow-green accents.
pub const OLIVE: Palette = Palette {
    bg: Rgb(0x12, 0x13, 0x0b),
    panel: Rgb(0x19, 0x1a, 0x10),
    line: Rgb(0x2e, 0x30, 0x1d),
    ink: Rgb(0xe6, 0xe6, 0xd2),
    soft: Rgb(0xa8, 0xa8, 0x8a),
    faint: Rgb(0x73, 0x73, 0x58),
    ice: Rgb(0xd4, 0xd9, 0x7a),
    amber: Rgb(0xf0, 0xa0, 0x50),
    ok: Rgb(0xa8, 0xd9, 0x77),
    neon: Rgb(0xc8, 0xe0, 0x4d),
    action: Rgb(0xc2, 0xcc, 0x5c),
    switch: Rgb(0xc2, 0xcc, 0x5c),
};

/// Night purple with magenta and cyan.
pub const NEON: Palette = Palette {
    bg: Rgb(0x0c, 0x0a, 0x14),
    panel: Rgb(0x13, 0x10, 0x1e),
    line: Rgb(0x2a, 0x23, 0x42),
    ink: Rgb(0xea, 0xe6, 0xff),
    soft: Rgb(0xa9, 0xa0, 0xd0),
    faint: Rgb(0x6e, 0x66, 0x94),
    ice: Rgb(0x00, 0xe5, 0xff),
    amber: Rgb(0xff, 0xcc, 0x00),
    ok: Rgb(0x39, 0xff, 0x88),
    neon: Rgb(0xff, 0x2b, 0xd6),
    action: Rgb(0xff, 0x2b, 0xd6),
    switch: Rgb(0x00, 0xe5, 0xff),
};

/// The dark styles; the first is the default.
pub const DARK_STYLES: [Style; 13] = [
    Style {
        id: "midnight",
        name: "Midnight",
        look: Look::Fixed(DARK),
    },
    Style {
        id: "graphite",
        name: "Graphite",
        look: Look::Fixed(GRAPHITE),
    },
    Style {
        id: "amber-terminal",
        name: "Amber terminal",
        look: Look::Fixed(AMBER_TERMINAL),
    },
    Style {
        id: "forest",
        name: "Forest",
        look: Look::Fixed(FOREST),
    },
    Style {
        id: "ocean",
        name: "Ocean",
        look: Look::Fixed(OCEAN),
    },
    Style {
        id: "plum",
        name: "Plum",
        look: Look::Fixed(PLUM),
    },
    Style {
        id: "ember",
        name: "Ember",
        look: Look::Fixed(EMBER),
    },
    Style {
        id: "cobalt",
        name: "Cobalt",
        look: Look::Fixed(COBALT),
    },
    Style {
        id: "crimson",
        name: "Crimson",
        look: Look::Fixed(CRIMSON),
    },
    Style {
        id: "olive",
        name: "Olive",
        look: Look::Fixed(OLIVE),
    },
    Style {
        id: "neon",
        name: "Neon",
        look: Look::Fixed(NEON),
    },
    CUSTOM,
    NONE,
];

/// The light styles; the first is the default.
pub const LIGHT_STYLES: [Style; 3] = [
    Style {
        id: "light",
        name: "Light",
        look: Look::Fixed(LIGHT),
    },
    CUSTOM,
    NONE,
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

/// The default style's colours: Midnight or Light. Custom starts from them.
pub fn default_palette(dark: bool) -> Palette {
    if dark { DARK } else { LIGHT }
}

/// The colours of the style at `index` in `styles(dark)` (the default if
/// there is none), with `custom` for Custom; `None` for the None style,
/// which uses the desktop's colours.
pub fn resolve(dark: bool, index: usize, custom: Palette) -> Option<Palette> {
    let styles = styles(dark);
    match styles.get(index).unwrap_or(&styles[0]).look {
        Look::Fixed(p) => Some(p),
        Look::Custom => Some(custom),
        Look::Desktop => None,
    }
}

/// Where the style called `id` is in `styles(dark)`.
pub fn find(dark: bool, id: &str) -> Option<usize> {
    styles(dark).iter().position(|s| s.id == id)
}

/// Adds the window stylesheet to the display in the given palette. The
/// returned provider can be passed to [`apply`] to switch palettes later.
pub fn install(palette: Option<&Palette>, dark: bool) -> gtk::CssProvider {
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

/// Loads `palette` (or, for `None`, the desktop's colours) into `provider`;
/// `dark` says which kind it is.
pub fn apply(provider: &gtk::CssProvider, palette: Option<&Palette>, dark: bool) {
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
pub fn css(p: Option<&Palette>) -> String {
    let mut out = String::new();
    match p {
        Some(p) => {
            let mut p = *p;
            for (_, name, c) in p.named() {
                let _ = writeln!(out, "@define-color k_{name} {c};");
            }
        }
        None => {
            for (name, color) in DESKTOP {
                let _ = writeln!(out, "@define-color k_{name} {color};");
            }
        }
    }
    out.push_str(include_str!("style.css"));
    out
}

/// The palette's colours taken from the GTK theme, for the None style.
/// These are the names GTK 3 themes defined and GTK 4 themes (Adwaita
/// included) still do.
const DESKTOP: [(&str, &str); 12] = [
    ("bg", "@theme_bg_color"),
    ("panel", "@theme_base_color"),
    ("line", "@borders"),
    ("ink", "@theme_fg_color"),
    ("soft", "mix(@theme_fg_color, @theme_bg_color, 0.3)"),
    ("faint", "mix(@theme_fg_color, @theme_bg_color, 0.5)"),
    ("ice", "@theme_selected_bg_color"),
    ("amber", "@warning_color"),
    ("ok", "@success_color"),
    ("neon", "@success_color"),
    ("action", "@theme_selected_bg_color"),
    ("switch", "@theme_selected_bg_color"),
];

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
        let graphite = find(true, "graphite").unwrap();
        assert_eq!(resolve(true, graphite, custom), Some(GRAPHITE));
        let custom_index = find(true, "custom").unwrap();
        assert_eq!(resolve(true, custom_index, custom).unwrap().bg, mine);
        assert_eq!(resolve(false, find(false, "none").unwrap(), custom), None);
        // Out of range is the default.
        assert_eq!(resolve(false, 99, custom), Some(LIGHT));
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
        // Custom then None, the desktop's colours, come last in both.
        for dark in [true, false] {
            let n = styles(dark).len();
            assert_eq!(find(dark, "custom"), Some(n - 2));
            assert_eq!(find(dark, "none"), Some(n - 1));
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
        for css in [css(Some(&DARK)), css(None)] {
            check_definitions(&css);
        }
    }

    fn check_definitions(css: &str) {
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
