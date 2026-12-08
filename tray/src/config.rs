//! The tray's settings in `iwdtray.conf`: the icon's colours, from
//! `[tray colors]`, and `[adapters]`.

use iwdtray_common::config::Config;

const ADAPTERS: &str = "adapters";
const AUTO_CONNECT_ALL: &str = "auto-connect-all";

/// Whether an adapter that appears while another is online may auto-connect
/// (`[adapters] auto-connect-all`); no unless set. Read afresh each time,
/// as it is only needed when an adapter appears.
pub fn auto_connect_all() -> bool {
    auto_connect_all_in(&Config::load())
}

fn auto_connect_all_in(config: &Config) -> bool {
    config.warn_unknown(ADAPTERS, &[AUTO_CONNECT_ALL]);
    match config.string(ADAPTERS, AUTO_CONNECT_ALL).as_deref() {
        None | Some("no" | "false" | "off" | "0") => false,
        Some("yes" | "true" | "on" | "1") => true,
        Some(other) => {
            log!(
                "iwdtray.conf: [{ADAPTERS}] {AUTO_CONNECT_ALL} = {other} is not yes or no; using no"
            );
            false
        }
    }
}

const GROUP: &str = "tray colors";
/// Leaves an icon in the icon theme's own colour.
const THEME: &str = "theme";

/// The states the tray colours its icon for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Connected,
    Connecting,
    Disconnected,
    WifiOff,
    NoWifiHardware,
    HotspotOn,
    HotspotOff,
}

impl Slot {
    /// Every slot, in `[tray colors]`' order.
    const ALL: [Self; 7] = [
        Self::Connected,
        Self::Connecting,
        Self::Disconnected,
        Self::WifiOff,
        Self::NoWifiHardware,
        Self::HotspotOn,
        Self::HotspotOff,
    ];

    /// Its setting in `[tray colors]`, and the colour when that isn't set.
    fn setting(self) -> (&'static str, &'static str) {
        match self {
            Self::Connected => ("connected", "#00ff00"),
            Self::Connecting => ("connecting", "#ffff00"),
            Self::Disconnected => ("disconnected", "#808080"),
            Self::WifiOff => ("wifi-off", "#808080"),
            Self::NoWifiHardware => ("no-wifi-hardware", "#808080"),
            Self::HotspotOn => ("hotspot-on", "#00ff00"),
            Self::HotspotOff => ("hotspot-off", "#808080"),
        }
    }
}

/// Tray icon colours as CSS colour strings (names, `#hex`, `rgb()`, `rgba()`),
/// by [`Slot`]; `None` keeps the icon theme's colour.
#[derive(Debug, PartialEq, Eq)]
pub struct Colors([Option<String>; 7]);

impl Colors {
    pub fn load() -> Self {
        Self::from_config(&Config::load())
    }

    fn from_config(config: &Config) -> Self {
        config.warn_unknown(GROUP, &Slot::ALL.map(|s| s.setting().0));
        Self(Slot::ALL.map(|slot| {
            let (key, default) = slot.setting();
            let value = config
                .string(GROUP, key)
                .unwrap_or_else(|| default.to_owned());
            if value == THEME {
                None
            } else if is_safe_color(&value) {
                Some(value)
            } else {
                log!("iwdtray.conf: [{GROUP}] {key} = {value} is not a colour; using {default}");
                Some(default.to_owned())
            }
        }))
    }

    /// The colour for `slot`, or `None` for the icon theme's own.
    pub fn get(&self, slot: Slot) -> Option<&str> {
        let index = Slot::ALL.iter().position(|s| *s == slot)?;
        self.0[index].as_deref()
    }
}

/// Colours are pasted into generated SVG, so allow only characters that CSS
/// colour syntax needs. Validity itself is left to the SVG renderer.
fn is_safe_color(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "#(),.% ".contains(c))
}

#[cfg(test)]
mod tests {
    use iwdtray_common::config::{Config, TEMPLATE};

    use super::{Colors, GROUP, Slot, auto_connect_all_in, is_safe_color};

    #[test]
    fn every_adapter_auto_connects_only_when_told_to() {
        let with = |text: &str| auto_connect_all_in(&Config::from_text(text));
        assert!(!with(""));
        assert!(!with("[adapters]\nauto-connect-all = no\n"));
        assert!(with("[adapters]\nauto-connect-all = yes\n"));
        assert!(with("[adapters]\nauto-connect-all = true\n"));
        assert!(!with("[adapters]\nauto-connect-all = maybe\n"));
        // The shipped file keeps the default.
        assert!(!with(TEMPLATE));
    }

    #[test]
    fn accepts_css_colors() {
        for c in [
            "lime",
            "#0f0",
            "#00ff0080",
            "rgb(0, 255, 0)",
            "rgba(0,100%,0,0.5)",
        ] {
            assert!(is_safe_color(c), "{c}");
        }
    }

    #[test]
    fn rejects_markup() {
        for c in ["", "red}</style><script>", "red;fill:blue", "\"red\""] {
            assert!(!is_safe_color(c), "{c}");
        }
    }

    #[test]
    fn colours_come_from_the_file_or_the_theme() {
        let c = Colors::from_config(&Config::from_text(
            "[tray colors]\nconnected = orange\nwifi-off = theme\nhotspot-on = red;x\n",
        ));
        assert_eq!(c.get(Slot::Connected), Some("orange"));
        assert_eq!(c.get(Slot::WifiOff), None);
        // Unsafe, so the default.
        assert_eq!(c.get(Slot::HotspotOn), Some("#00ff00"));
        assert_eq!(c.get(Slot::Connecting), Some("#ffff00"));
    }

    #[test]
    fn the_shipped_file_lists_every_colour_at_its_default() {
        let config = Config::from_text(TEMPLATE);
        assert_eq!(
            Colors::from_config(&config),
            Colors::from_config(&Config::from_files(&[]))
        );
        for slot in Slot::ALL {
            let (key, _) = slot.setting();
            assert!(config.string(GROUP, key).is_some(), "{key} missing");
        }
    }
}
