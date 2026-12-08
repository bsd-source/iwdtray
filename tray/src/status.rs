//! What the tray shows: a snapshot of iwd's state, and its icon and title.

use crate::config::{Colors, Slot};

use iwdtray_common::iwd::SIGNAL_THRESHOLDS;

/// Icons by iwd signal level, strongest first (see `signal_level`).
const SIGNAL_ICONS: [&str; SIGNAL_THRESHOLDS.len() + 1] = [
    "network-wireless-signal-excellent-symbolic",
    "network-wireless-signal-good-symbolic",
    "network-wireless-signal-ok-symbolic",
    "network-wireless-signal-weak-symbolic",
    "network-wireless-signal-none-symbolic",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    IwdNotRunning,
    NoDevice,
    AdapterOff,
    DeviceOff,
    Disconnected,
    Connecting {
        ssid: Option<String>,
    },
    Connected {
        ssid: Option<String>,
        level: Option<u8>,
    },
    AccessPoint {
        started: bool,
    },
    AdHoc {
        started: bool,
    },
}

impl Status {
    pub fn icon_name(&self) -> &'static str {
        match self {
            Self::IwdNotRunning => "network-wireless-error-symbolic",
            Self::NoDevice | Self::AdapterOff => "network-wireless-hardware-disabled-symbolic",
            Self::DeviceOff => "network-wireless-disabled-symbolic",
            Self::Disconnected => "network-wireless-offline-symbolic",
            Self::Connecting { .. } => "network-wireless-acquiring-symbolic",
            Self::Connected { level: None, .. } => "network-wireless-connected-symbolic",
            Self::Connected { level: Some(l), .. } => {
                SIGNAL_ICONS[usize::from(*l).min(SIGNAL_ICONS.len() - 1)]
            }
            Self::AccessPoint { .. } | Self::AdHoc { .. } => "network-wireless-hotspot-symbolic",
        }
    }

    /// The configured colour for this state, or `None` to use the theme's.
    pub fn color<'a>(&self, c: &'a Colors) -> Option<&'a str> {
        let slot = match self {
            Self::IwdNotRunning => return None,
            Self::NoDevice | Self::AdapterOff => Slot::NoWifiHardware,
            Self::DeviceOff => Slot::WifiOff,
            Self::Disconnected => Slot::Disconnected,
            Self::Connecting { .. } => Slot::Connecting,
            Self::Connected { .. } => Slot::Connected,
            // Ad-hoc is a rarely used, deprecated mode; it shares the
            // hotspot's colours.
            Self::AccessPoint { started: true } | Self::AdHoc { started: true } => Slot::HotspotOn,
            Self::AccessPoint { started: false } | Self::AdHoc { started: false } => {
                Slot::HotspotOff
            }
        };
        c.get(slot)
    }

    pub fn title(&self) -> String {
        let network = |ssid: &Option<String>| ssid.as_deref().unwrap_or("a network").to_owned();
        match self {
            Self::IwdNotRunning => "iwd is not running".into(),
            Self::NoDevice => "No wireless device found".into(),
            Self::AdapterOff => "Wireless hardware is disabled".into(),
            Self::DeviceOff => "Wireless interface is disabled".into(),
            Self::Disconnected => "Not connected to any wireless network".into(),
            Self::Connecting { ssid } => format!("Connecting to {}", network(ssid)),
            Self::Connected { ssid, .. } => format!("Connected to {}", network(ssid)),
            Self::AccessPoint { started: true } => "Access point is up".into(),
            Self::AccessPoint { started: false } => "Access point is down".into(),
            Self::AdHoc { started: true } => "Ad-hoc node is up".into(),
            Self::AdHoc { started: false } => "Ad-hoc node is down".into(),
        }
    }

    /// A few words for one device among several, such as "Disabled".
    pub fn short(&self) -> String {
        let network = |ssid: &Option<String>| ssid.as_deref().unwrap_or("a network").to_owned();
        match self {
            Self::IwdNotRunning => "iwd not running".into(),
            Self::NoDevice => "Not found".into(),
            Self::AdapterOff => "Radio off".into(),
            Self::DeviceOff => "Disabled".into(),
            Self::Disconnected => "Not connected".into(),
            Self::Connecting { ssid } => format!("Connecting to {}", network(ssid)),
            Self::Connected { ssid, .. } => format!("Connected to {}", network(ssid)),
            Self::AccessPoint { started: true } => "Hotspot on".into(),
            Self::AccessPoint { started: false } => "Hotspot off".into(),
            Self::AdHoc { started: true } => "Ad-hoc on".into(),
            Self::AdHoc { started: false } => "Ad-hoc off".into(),
        }
    }
}

/// iwd's state for the tray: each device's status, by object path, and the
/// best of them, which the icon shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub best: Status,
    /// (device name, status) for every device; empty without iwd or devices.
    pub devices: Vec<(String, Status)>,
}

impl Summary {
    /// A state with no devices to list, such as iwd not running.
    pub fn single(status: Status) -> Self {
        Self {
            best: status,
            devices: Vec::new(),
        }
    }

    /// Picks the best of `devices`; on a tie, the first, which is usually
    /// the built-in card.
    pub fn of(devices: Vec<(String, Status)>) -> Self {
        let best = devices
            .iter()
            .map(|(_, status)| status)
            .min_by_key(|status| status.rank())
            .cloned()
            .unwrap_or(Status::NoDevice);
        Self { best, devices }
    }

    /// The tooltip's lines: with several devices, one each, such as
    /// "wlan3: Disabled", which between them say all a heading would;
    /// with one, its full sentence.
    pub fn tooltip(&self) -> Vec<String> {
        if self.devices.len() < 2 {
            return vec![self.best.title()];
        }
        self.devices
            .iter()
            .map(|(name, status)| format!("{name}: {}", status.short()))
            .collect()
    }
}

impl Status {
    /// How much this state says about being online, lowest first: a link
    /// (strongest signal first), then a running hotspot, then progress
    /// towards a link, then the ways a device can be idle or off.
    fn rank(&self) -> (u8, u8) {
        match self {
            // An unknown level sorts after every known one.
            Self::Connected { level, .. } => (0, level.unwrap_or(u8::MAX)),
            Self::AccessPoint { started: true } => (1, 0),
            Self::AdHoc { started: true } => (1, 1),
            Self::Connecting { .. } => (2, 0),
            Self::Disconnected => (3, 0),
            Self::AccessPoint { started: false } | Self::AdHoc { started: false } => (4, 0),
            Self::DeviceOff => (5, 0),
            Self::AdapterOff => (6, 0),
            Self::NoDevice => (7, 0),
            Self::IwdNotRunning => (8, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected(ssid: &str, level: Option<u8>) -> Status {
        Status::Connected {
            ssid: Some(ssid.into()),
            level,
        }
    }

    #[test]
    fn the_strongest_link_wins() {
        let s = Summary::of(vec![
            ("wlan0".into(), connected("Home", Some(2))),
            ("wlan3".into(), connected("Cafe", Some(0))),
            ("wlan4".into(), Status::Disconnected),
        ]);
        assert_eq!(s.best, connected("Cafe", Some(0)));
        assert_eq!(
            s.tooltip(),
            [
                "wlan0: Connected to Home",
                "wlan3: Connected to Cafe",
                "wlan4: Not connected",
            ]
        );
    }

    #[test]
    fn a_link_beats_a_hotspot_and_a_hotspot_beats_idle() {
        let hotspot = Status::AccessPoint { started: true };
        let s = Summary::of(vec![
            ("wlan0".into(), hotspot.clone()),
            ("wlan3".into(), connected("Home", None)),
        ]);
        assert_eq!(s.best, connected("Home", None));
        let s = Summary::of(vec![
            ("wlan0".into(), Status::Disconnected),
            ("wlan3".into(), hotspot.clone()),
        ]);
        assert_eq!(s.best, hotspot);
    }

    #[test]
    fn ties_go_to_the_first_device() {
        let s = Summary::of(vec![
            ("wlan0".into(), connected("Home", Some(1))),
            ("wlan3".into(), connected("Office", Some(1))),
        ]);
        assert_eq!(s.best, connected("Home", Some(1)));
    }

    #[test]
    fn one_device_keeps_its_full_sentence() {
        let s = Summary::of(vec![("wlan0".into(), Status::DeviceOff)]);
        assert_eq!(s.best, Status::DeviceOff);
        assert_eq!(s.tooltip(), ["Wireless interface is disabled"]);
        assert_eq!(Summary::of(Vec::new()).best, Status::NoDevice);
    }

    #[test]
    fn signal_level_picks_icon() {
        let s = Status::Connected {
            ssid: Some("home".into()),
            level: Some(0),
        };
        assert_eq!(s.icon_name(), "network-wireless-signal-excellent-symbolic");
        assert_eq!(s.title(), "Connected to home");
    }

    #[test]
    fn out_of_range_level_is_clamped() {
        let s = Status::Connected {
            ssid: None,
            level: Some(200),
        };
        assert_eq!(s.icon_name(), "network-wireless-signal-none-symbolic");
    }

    #[test]
    fn unknown_level_uses_generic_icons() {
        assert_eq!(
            Status::Connecting { ssid: None }.icon_name(),
            "network-wireless-acquiring-symbolic"
        );
        assert_eq!(
            Status::Connected {
                ssid: None,
                level: None
            }
            .title(),
            "Connected to a network"
        );
    }
}
