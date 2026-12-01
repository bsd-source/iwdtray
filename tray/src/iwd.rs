//! Watches iwd on the system bus and reduces its state to a [`Status`] for
//! each wireless device.
//!
//! Rather than tracking individual objects (the source of most lifetime bugs
//! in the C version), every change iwd reports triggers a full recompute
//! from the object manager's cache, which holds only a handful of objects.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gio::glib;
use gio::prelude::*;

use iwdtray_common::iwd::{
    self as shared, DEFAULT_TIMEOUT, IFACE_ADHOC, IFACE_AP, IFACE_DIAGNOSTIC, IFACE_SIGNAL_AGENT,
    IFACE_STATION, SIGNAL_THRESHOLDS, prop_bool, prop_str,
};

use crate::export::Exported;
use crate::status::Status;

/// Our signal level agent's object path on the system bus connection. One
/// agent serves every station: iwd says which one each report is for.
const SIGNAL_AGENT_PATH: &str = "/io/github/bsd_source/iwdtray/SignalLevelAgent";

const SIGNAL_AGENT_XML: &str = r#"
<node>
  <interface name="net.connman.iwd.SignalLevelAgent">
    <method name="Release"><arg name="device" type="o"/></method>
    <method name="Changed"><arg name="device" type="o"/><arg name="level" type="y"/></method>
  </interface>
</node>"#;

/// One tray icon's worth of state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The device's object path and interface name (`wlan0`); `None` for
    /// the single entry shown while iwd is down or has no device.
    pub device: Option<(String, String)>,
    pub status: Status,
}

impl Entry {
    fn without_device(status: Status) -> Self {
        Self {
            device: None,
            status,
        }
    }
}

/// Called with every entry whenever any of them changes.
type OnChange = Box<dyn Fn(&[Entry])>;

/// Keeps iwd under watch for as long as it is alive.
pub struct Monitor {
    inner: Rc<Inner>,
    _signal_agent: Exported,
}

struct Inner {
    manager: gio::DBusObjectManagerClient,
    on_change: OnChange,
    last: RefCell<Option<Vec<Entry>>>,
    /// The stations shown, by object path.
    followed: RefCell<HashMap<String, Followed>>,
    /// Numbers each diagnostics request, so a late reply for an earlier
    /// link is ignored.
    next_ask: Cell<u64>,
}

/// What we know about a station. Dropped when the station goes away, so
/// one that reappears (iwd restart, mode change, card plugged back in) is
/// registered with again.
#[derive(Default)]
struct Followed {
    /// The link's signal level, from the agent or the diagnostics.
    level: Option<u8>,
    /// The diagnostics request in flight for the link's starting level.
    asking: Option<u64>,
}

impl Monitor {
    /// Starts watching iwd. `on_change` is called immediately with an entry
    /// per device, and again whenever any of them changes.
    pub fn new(on_change: impl Fn(&[Entry]) + 'static) -> Result<Self, glib::Error> {
        Self::with_manager(shared::manager()?, on_change)
    }

    /// Like [`Monitor::new`], with a given object manager (tests use a fake
    /// iwd on a private bus).
    pub fn with_manager(
        manager: gio::DBusObjectManagerClient,
        on_change: impl Fn(&[Entry]) + 'static,
    ) -> Result<Self, glib::Error> {
        let inner = Rc::new(Inner {
            manager,
            on_change: Box::new(on_change),
            last: RefCell::new(None),
            followed: RefCell::default(),
            next_ask: Cell::new(0),
        });

        let signal_agent = export_signal_agent(&inner)?;
        let weak = Rc::downgrade(&inner);
        shared::on_any_change(&inner.manager, move || {
            if let Some(inner) = weak.upgrade() {
                inner.update();
            }
        });
        inner.update();

        Ok(Self {
            inner,
            _signal_agent: signal_agent,
        })
    }

    /// The object manager mirroring iwd, shared with the agent.
    pub fn manager(&self) -> &gio::DBusObjectManagerClient {
        &self.inner.manager
    }
}

fn export_signal_agent(inner: &Rc<Inner>) -> Result<Exported, glib::Error> {
    let weak: Weak<Inner> = Rc::downgrade(inner);
    Exported::new(
        &inner.manager.connection(),
        SIGNAL_AGENT_PATH,
        SIGNAL_AGENT_XML,
        IFACE_SIGNAL_AGENT,
        |b| {
            b.method_call(move |_, sender, _, _, method, params, invocation| {
                let Some(inner) = weak.upgrade() else {
                    return invocation.return_value(None);
                };
                // Only iwd itself may report signal levels.
                let Some(invocation) = shared::only_iwd(&inner.manager, sender, invocation) else {
                    return;
                };
                invocation.return_value(None);
                let station = params.child_value(0);
                let level = match method {
                    "Changed" => params.child_value(1).get::<u8>(),
                    // The station is going away; it is registered with
                    // again if it comes back.
                    _ => None,
                };
                inner.set_level(station.str().unwrap_or_default(), level);
            })
        },
    )
}

impl Inner {
    fn update(self: &Rc<Self>) {
        let entries = self.compute();
        if self.last.borrow().as_ref() != Some(&entries) {
            self.last.replace(Some(entries.clone()));
            (self.on_change)(&entries);
        }
    }

    fn compute(self: &Rc<Self>) -> Vec<Entry> {
        if self.manager.name_owner().is_none() {
            self.followed.borrow_mut().clear();
            return vec![Entry::without_device(Status::IwdNotRunning)];
        }
        let devices = shared::devices(&self.manager);
        if devices.is_empty() {
            self.followed.borrow_mut().clear();
            return vec![Entry::without_device(Status::NoDevice)];
        }
        let entries: Vec<Entry> = devices
            .iter()
            .map(|device| {
                let path = device.object_path().to_string();
                let name = prop_str(device, "Name").unwrap_or_else(|| path.clone());
                let status = match self.station(device) {
                    Ok(station) => self.station_status(&station),
                    Err(status) => status,
                };
                Entry {
                    device: Some((path, name)),
                    status,
                }
            })
            .collect();
        // Forget stations that went away (mode change, device off or
        // unplugged), so they are registered with again if they return.
        // Station and device share an object path.
        self.followed.borrow_mut().retain(|path, _| {
            devices.iter().any(|d| d.object_path().as_str() == path)
                && self.proxy(path, IFACE_STATION).is_some()
        });
        entries
    }

    /// `device`'s station, or the device's status when it has none.
    fn station(&self, device: &gio::DBusProxy) -> Result<gio::DBusProxy, Status> {
        let adapter_powered =
            shared::adapter(&self.manager, device).and_then(|a| prop_bool(&a, "Powered"));
        if adapter_powered == Some(false) {
            return Err(Status::AdapterOff);
        }
        if prop_bool(device, "Powered") == Some(false) {
            return Err(Status::DeviceOff);
        }
        let path = device.object_path();
        if let Some(station) = self.proxy(&path, IFACE_STATION) {
            return Ok(station);
        }
        if let Some(ap) = self.proxy(&path, IFACE_AP) {
            return Err(Status::AccessPoint {
                started: prop_bool(&ap, "Started") == Some(true),
            });
        }
        if let Some(adhoc) = self.proxy(&path, IFACE_ADHOC) {
            return Err(Status::AdHoc {
                started: prop_bool(&adhoc, "Started") == Some(true),
            });
        }
        // Mode is switching; the next interface-added event fills this in.
        Err(Status::Disconnected)
    }

    fn station_status(self: &Rc<Self>, station: &gio::DBusProxy) -> Status {
        let path = station.object_path().to_string();
        let new = !self.followed.borrow().contains_key(&path);
        if new {
            self.followed
                .borrow_mut()
                .insert(path.clone(), Followed::default());
            register_signal_agent(station);
        }
        let ssid = || shared::connected_ssid(&self.manager, station);
        let state = prop_str(station, "State").unwrap_or_default();
        if shared::is_connected(&state) {
            let level = self.followed.borrow().get(&path).and_then(|f| f.level);
            if level.is_none() {
                self.ask_level(station);
            }
            return Status::Connected {
                ssid: ssid(),
                level,
            };
        }
        // A level belongs to one link. iwd reports one only when the
        // signal crosses a threshold, so the next link's starting level is
        // read from its diagnostics instead.
        if let Some(f) = self.followed.borrow_mut().get_mut(&path) {
            f.level = None;
            f.asking = None;
        }
        if state == "connecting" {
            Status::Connecting { ssid: ssid() }
        } else {
            Status::Disconnected
        }
    }

    fn proxy(&self, path: &str, iface: &str) -> Option<gio::DBusProxy> {
        shared::proxy(&self.manager, path, iface)
    }

    /// Records a station's signal level (`None` to forget it) and shows it.
    fn set_level(self: &Rc<Self>, station: &str, level: Option<u8>) {
        let changed = match self.followed.borrow_mut().get_mut(station) {
            Some(f) => {
                f.level = level;
                f.asking = None;
                true
            }
            None => false,
        };
        if changed {
            self.update();
        }
    }

    /// Reads a newly connected station's signal from its diagnostics, for
    /// the icon until iwd's agent reports a change.
    fn ask_level(self: &Rc<Self>, station: &gio::DBusProxy) {
        let path = station.object_path().to_string();
        // The interface can lag the connection; the next update retries.
        let Some(diagnostic) = self.proxy(&path, IFACE_DIAGNOSTIC) else {
            return;
        };
        let id = self.next_ask.get() + 1;
        {
            let mut followed = self.followed.borrow_mut();
            let Some(f) = followed.get_mut(&path).filter(|f| f.asking.is_none()) else {
                return;
            };
            f.asking = Some(id);
        }
        self.next_ask.set(id);
        let weak = Rc::downgrade(self);
        shared::fetch(&diagnostic, "GetDiagnostics", "a{sv}", move |dict| {
            let rssi = dict.and_then(|d| {
                glib::VariantDict::new(Some(&d))
                    .lookup::<i16>("RSSI")
                    .ok()
                    .flatten()
            });
            let Some(inner) = weak.upgrade() else { return };
            // Only for the request still in flight: the link may have
            // dropped, or the agent reported a level, meanwhile.
            let current = inner
                .followed
                .borrow()
                .get(&path)
                .is_some_and(|f| f.asking == Some(id));
            if !current {
                return;
            }
            match rssi {
                Some(rssi) => inner.set_level(&path, Some(shared::signal_level(rssi))),
                // Failed: ask again on the next update, or the icon would
                // show no level until iwd's agent reports a change.
                None => {
                    if let Some(f) = inner.followed.borrow_mut().get_mut(&path) {
                        f.asking = None;
                    }
                }
            }
        });
    }
}

/// Asks `station` to report signal level changes to our agent.
fn register_signal_agent(station: &gio::DBusProxy) {
    let path = station.object_path();
    let args = (
        glib::variant::ObjectPath::try_from(SIGNAL_AGENT_PATH).expect("valid path"),
        SIGNAL_THRESHOLDS.to_vec(),
    );
    shared::call(
        station,
        "RegisterSignalLevelAgent",
        Some(&args.to_variant()),
        DEFAULT_TIMEOUT,
        move |result| {
            // Without an agent the icon still shows the connection state,
            // just not the signal strength. Not retried until the station
            // reappears, to avoid hammering iwd.
            if let Err(e) = result {
                eprintln!("Signal level agent not registered for {path}: {e}");
            }
        },
    );
}

/// Against a fake iwd on a private bus (see the `mock-iwd` crate).
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use gio::glib;
    use gio::prelude::*;
    use mock_iwd::{ADAPTER, ADAPTER2, DEVICE, DEVICE2, HOME, MockIwd, run_until, with_context};

    use super::{Entry, Monitor};
    use crate::status::Status;

    const WAIT: Duration = Duration::from_secs(5);

    /// The first entry's status after each change: the fake has one device
    /// unless a test adds another.
    type Seen = Rc<RefCell<Vec<Status>>>;
    /// Every entry after each change.
    type SeenAll = Rc<RefCell<Vec<Vec<Entry>>>>;

    fn watch(iwd: &MockIwd) -> (Monitor, Seen) {
        let (monitor, seen, _) = watch_all(iwd);
        (monitor, seen)
    }

    fn watch_all(iwd: &MockIwd) -> (Monitor, Seen, SeenAll) {
        let seen: Seen = Rc::default();
        let all: SeenAll = Rc::default();
        let (s, a) = (Rc::clone(&seen), Rc::clone(&all));
        let manager = iwdtray_common::iwd::manager_on(&iwd.connect()).expect("object manager");
        let monitor = Monitor::with_manager(manager, move |entries| {
            s.borrow_mut().push(entries[0].status.clone());
            a.borrow_mut().push(entries.to_vec());
        })
        .expect("monitor starts");
        (monitor, seen, all)
    }

    /// The latest status of each device, by interface name.
    fn by_name(all: &SeenAll) -> Vec<(String, Status)> {
        all.borrow()
            .last()
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|e| Some((e.device.clone()?.1, e.status.clone())))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn reaches(ctx: &glib::MainContext, seen: &Seen, want: &Status) -> bool {
        run_until(ctx, WAIT, || seen.borrow().last() == Some(want))
    }

    fn connected(level: Option<u8>) -> Status {
        Status::Connected {
            ssid: Some("Lighthouse".into()),
            level,
        }
    }

    #[test]
    fn shows_the_connection_and_its_signal_level() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, seen) = watch(&iwd);
            // The starting level comes from the diagnostics (-46 dBm).
            assert!(
                reaches(ctx, &seen, &connected(Some(0))),
                "got {:?}",
                seen.borrow()
            );

            // The tray registers for signal levels, then follows them.
            assert!(run_until(ctx, WAIT, || iwd
                .calls()
                .iter()
                .any(|c| c.starts_with("Station.RegisterSignalLevelAgent"))));
            iwd.signal_level(1);
            assert!(
                reaches(ctx, &seen, &connected(Some(1))),
                "got {:?}",
                seen.borrow()
            );
        });
    }

    #[test]
    fn follows_connecting_and_disconnecting() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, seen) = watch(&iwd);
            assert!(reaches(ctx, &seen, &connected(Some(0))));
            assert!(run_until(ctx, WAIT, || iwd
                .calls()
                .iter()
                .any(|c| c.starts_with("Station.RegisterSignalLevelAgent"))));
            iwd.signal_level(1);
            assert!(reaches(ctx, &seen, &connected(Some(1))));
            iwd.set(DEVICE, "Station", "State", "connecting");
            let connecting = Status::Connecting {
                ssid: Some("Lighthouse".into()),
            };
            assert!(reaches(ctx, &seen, &connecting), "got {:?}", seen.borrow());
            iwd.set(DEVICE, "Station", "State", "disconnected");
            assert!(reaches(ctx, &seen, &Status::Disconnected));
            // The next link's level is read afresh, not carried over.
            iwd.set(DEVICE, "Station", "State", "connected");
            assert!(
                reaches(ctx, &seen, &connected(Some(0))),
                "got {:?}",
                seen.borrow()
            );
        });
    }

    #[test]
    fn reports_the_device_and_adapter_turned_off() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, seen) = watch(&iwd);
            iwd.set(DEVICE, "Device", "Powered", false);
            assert!(
                reaches(ctx, &seen, &Status::DeviceOff),
                "got {:?}",
                seen.borrow()
            );
            iwd.set(ADAPTER, "Adapter", "Powered", false);
            assert!(
                reaches(ctx, &seen, &Status::AdapterOff),
                "got {:?}",
                seen.borrow()
            );
        });
    }

    #[test]
    fn shows_a_running_hotspot() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, seen) = watch(&iwd);
            assert!(reaches(ctx, &seen, &connected(Some(0))));
            iwd.remove_interface(DEVICE, "Station");
            iwd.add_interface(DEVICE, "AccessPoint", &[("Started", true.to_variant())]);
            assert!(
                reaches(ctx, &seen, &Status::AccessPoint { started: true }),
                "got {:?}",
                seen.borrow()
            );
        });
    }

    #[test]
    fn follows_the_signal_again_after_a_hotspot() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, seen) = watch(&iwd);
            let registrations = || {
                iwd.calls()
                    .iter()
                    .filter(|c| c.starts_with("Station.RegisterSignalLevelAgent"))
                    .count()
            };
            assert!(reaches(ctx, &seen, &connected(Some(0))));
            assert!(run_until(ctx, WAIT, || registrations() == 1));
            // iwd drops the signal agent along with the station.
            iwd.switch_mode("ap");
            assert!(reaches(ctx, &seen, &Status::AccessPoint { started: false }));
            iwd.switch_mode("station");
            iwd.set(
                DEVICE,
                "Station",
                "ConnectedNetwork",
                glib::variant::ObjectPath::try_from(HOME).expect("valid path"),
            );
            iwd.set(DEVICE, "Station", "State", "connected");
            assert!(
                reaches(ctx, &seen, &connected(Some(0))),
                "got {:?}",
                seen.borrow()
            );
            assert!(run_until(ctx, WAIT, || registrations() == 2));
            iwd.signal_level(3);
            assert!(reaches(ctx, &seen, &connected(Some(3))));
        });
    }

    #[test]
    fn notices_iwd_stopping() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, seen) = watch(&iwd);
            assert!(reaches(ctx, &seen, &connected(Some(0))));
            iwd.stop_iwd();
            assert!(
                reaches(ctx, &seen, &Status::IwdNotRunning),
                "got {:?}",
                seen.borrow()
            );
            // Back again: the status returns and the signal agent is
            // registered with the new iwd.
            iwd.start_iwd();
            assert!(
                reaches(ctx, &seen, &connected(Some(0))),
                "got {:?}",
                seen.borrow()
            );
            let registrations = || {
                iwd.calls()
                    .iter()
                    .filter(|c| c.starts_with("Station.RegisterSignalLevelAgent"))
                    .count()
            };
            assert!(run_until(ctx, WAIT, || registrations() == 2));
        });
    }

    #[test]
    fn shows_each_device() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, _, all) = watch_all(&iwd);
            assert!(run_until(ctx, WAIT, || by_name(&all)
                == [("wlan0".to_owned(), connected(Some(0)))]));
            iwd.add_second_device();
            let both = || {
                by_name(&all)
                    == [
                        ("wlan0".to_owned(), connected(Some(0))),
                        ("wlan1".to_owned(), Status::Disconnected),
                    ]
            };
            assert!(run_until(ctx, WAIT, both), "got {:?}", by_name(&all));
            // Each station gets its own signal level agent registration.
            let registrations = || {
                iwd.calls()
                    .iter()
                    .filter(|c| c.starts_with("Station.RegisterSignalLevelAgent"))
                    .count()
            };
            assert!(run_until(ctx, WAIT, || registrations() == 2));

            // The second card connects; its level goes to its own entry.
            iwd.set(
                DEVICE2,
                "Station",
                "ConnectedNetwork",
                glib::variant::ObjectPath::try_from(HOME).expect("valid path"),
            );
            iwd.set(DEVICE2, "Station", "State", "connected");
            assert!(run_until(ctx, WAIT, || by_name(&all)
                .get(1)
                .is_some_and(|(_, s)| *s == connected(Some(0)))));
            iwd.signal_level_on(DEVICE2, 3);
            let levels = || {
                by_name(&all)
                    == [
                        ("wlan0".to_owned(), connected(Some(0))),
                        ("wlan1".to_owned(), connected(Some(3))),
                    ]
            };
            assert!(run_until(ctx, WAIT, levels), "got {:?}", by_name(&all));

            // One card's adapter off doesn't touch the other's entry.
            iwd.set(ADAPTER2, "Adapter", "Powered", false);
            let off = || {
                by_name(&all)
                    == [
                        ("wlan0".to_owned(), connected(Some(0))),
                        ("wlan1".to_owned(), Status::AdapterOff),
                    ]
            };
            assert!(run_until(ctx, WAIT, off), "got {:?}", by_name(&all));
        });
    }

    #[test]
    fn drops_an_unplugged_device_and_follows_it_again_when_back() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, _, all) = watch_all(&iwd);
            // One registration per station: wlan0's and wlan1's, then
            // wlan1's again once it is plugged back in.
            let registrations = || {
                iwd.calls()
                    .iter()
                    .filter(|c| c.starts_with("Station.RegisterSignalLevelAgent"))
                    .count()
            };
            iwd.add_second_device();
            assert!(run_until(ctx, WAIT, || by_name(&all).len() == 2));
            assert!(run_until(ctx, WAIT, || registrations() == 2));
            iwd.remove_second_device();
            assert!(
                run_until(ctx, WAIT, || by_name(&all)
                    == [("wlan0".to_owned(), connected(Some(0)))]),
                "got {:?}",
                by_name(&all)
            );
            iwd.add_second_device();
            assert!(run_until(ctx, WAIT, || registrations() == 3));
        });
    }

    #[test]
    fn one_entry_without_any_device() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, _, all) = watch_all(&iwd);
            assert!(run_until(ctx, WAIT, || by_name(&all).len() == 1));
            iwd.remove_interface(DEVICE, "Station");
            iwd.remove_interface(DEVICE, "StationDiagnostic");
            iwd.remove_interface(DEVICE, "Device");
            let none = || {
                all.borrow().last().map(Vec::as_slice)
                    == Some(
                        &[Entry {
                            device: None,
                            status: Status::NoDevice,
                        }][..],
                    )
            };
            assert!(run_until(ctx, WAIT, none), "got {:?}", all.borrow().last());
        });
    }
}
