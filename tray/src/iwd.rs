//! Watches iwd on the system bus and reduces its state to a [`Summary`]:
//! a [`Status`] for each wireless device, and the one the icon shows.
//!
//! Rather than tracking individual objects (the source of most lifetime bugs
//! in the C version), every change iwd reports triggers a full recompute
//! from the object manager's cache, which holds only a handful of objects.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gio::glib;
use gio::prelude::*;

use iwdtray_common::iwd::{
    self as shared, DEFAULT_TIMEOUT, IFACE_ADHOC, IFACE_AP, IFACE_DIAGNOSTIC, IFACE_SIGNAL_AGENT,
    IFACE_STATION, SIGNAL_THRESHOLDS, prop_bool, prop_str,
};

use crate::config;
use crate::export::Exported;
use crate::status::{Status, Summary};

/// How long after a station appears (an adapter plugged in or powered on,
/// a hotspot stopped, iwd started) it counts as new: any link it makes is
/// iwd's auto-connect rather than the user's choice. iwd scans and joins a
/// saved network well within it.
const AUTO_CONNECT_WINDOW: Duration = Duration::from_secs(30);

/// Our signal level agent's object path on the system bus connection.
const SIGNAL_AGENT_PATH: &str = "/io/github/bsd_source/iwdtray/SignalLevelAgent";

const SIGNAL_AGENT_XML: &str = r#"
<node>
  <interface name="net.connman.iwd.SignalLevelAgent">
    <method name="Release"><arg name="device" type="o"/></method>
    <method name="Changed"><arg name="device" type="o"/><arg name="level" type="y"/></method>
  </interface>
</node>"#;

/// Keeps iwd under watch for as long as it is alive.
pub struct Monitor {
    inner: Rc<Inner>,
    _signal_agent: Exported,
}

struct Inner {
    manager: gio::DBusObjectManagerClient,
    on_change: Box<dyn Fn(&Summary)>,
    last: RefCell<Option<Summary>>,
    /// Every station, by object path.
    followed: RefCell<HashMap<String, Followed>>,
    /// Numbers each diagnostics request, so a late reply for an earlier
    /// link is ignored.
    next_ask: Cell<u64>,
}

/// What we know about a station. Dropped when the station goes away, so
/// one that reappears (iwd restart, mode change) is registered with again.
#[derive(Default)]
struct Followed {
    /// The link's signal level, from the agent or the diagnostics.
    level: Option<u8>,
    /// The diagnostics request in flight for the link's starting level.
    asking: Option<u64>,
    /// Until when the station counts as new, while it hasn't been judged
    /// yet; see [`AUTO_CONNECT_WINDOW`].
    new_until: Option<Instant>,
    /// Told to stop auto-connecting; set until it is back to idle, so a
    /// link it is leaving isn't asked for its signal, and isn't counted as
    /// online when judging other stations.
    stopped: bool,
    /// Judged to be held back while in the middle of connecting, which
    /// iwd mishandles being interrupted in (it has crashed on it); it is
    /// told once that has finished, and its link, made by iwd, doesn't
    /// count as a network of its own.
    pending: bool,
}

impl Monitor {
    /// Starts watching iwd. `on_change` is called immediately with the current
    /// summary and again whenever it changes.
    pub fn new(on_change: impl Fn(&Summary) + 'static) -> Result<Self, glib::Error> {
        Self::with_manager(shared::manager()?, on_change)
    }

    /// Like [`Monitor::new`], with a given object manager (tests use a fake
    /// iwd on a private bus).
    pub fn with_manager(
        manager: gio::DBusObjectManagerClient,
        on_change: impl Fn(&Summary) + 'static,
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
        let summary = self.compute();
        if self.last.borrow().as_ref() != Some(&summary) {
            self.last.replace(Some(summary.clone()));
            (self.on_change)(&summary);
        }
    }

    fn compute(self: &Rc<Self>) -> Summary {
        if self.manager.name_owner().is_none() {
            self.followed.borrow_mut().clear();
            return Summary::single(Status::IwdNotRunning);
        }
        let devices: Vec<(String, Result<gio::DBusProxy, Status>)> = shared::devices(&self.manager)
            .iter()
            .map(|device| {
                let name = prop_str(device, "Name").unwrap_or_default();
                (name, self.station(device))
            })
            .collect();
        let stations: Vec<gio::DBusProxy> = devices
            .iter()
            .filter_map(|(_, station)| station.as_ref().ok().cloned())
            .collect();
        self.track(&stations);
        // Before reading the statuses, so a station stopped now isn't
        // asked for its signal.
        self.hold_back_new(&stations);
        Summary::of(
            devices
                .into_iter()
                .map(|(name, station)| {
                    let status = match station {
                        Ok(station) => self.station_status(&station),
                        Err(status) => status,
                    };
                    (name, status)
                })
                .collect(),
        )
    }

    /// Starts following stations that appeared, and forgets ones that went
    /// away, so they are registered with again if they come back.
    fn track(&self, stations: &[gio::DBusProxy]) {
        let mut followed = self.followed.borrow_mut();
        followed.retain(|path, _| {
            stations
                .iter()
                .any(|s| s.object_path().as_str() == path.as_str())
        });
        for station in stations {
            let path = station.object_path().to_string();
            if followed.contains_key(&path) {
                continue;
            }
            // One already linked when first seen (the tray starting) was
            // linked before we could tell how, so it is left alone.
            let linked = prop_str(station, "State").is_some_and(|s| shared::is_connected(&s));
            followed.insert(
                path,
                Followed {
                    new_until: (!linked).then(|| Instant::now() + AUTO_CONNECT_WINDOW),
                    ..Followed::default()
                },
            );
            register_signal_agent(station);
        }
    }

    /// The device's station, or the device's status when it has none.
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
        let state = prop_str(station, "State").unwrap_or_default();
        let ssid = || shared::connected_ssid(&self.manager, station);
        if shared::is_connected(&state) {
            let (level, stopped) = self
                .followed
                .borrow()
                .get(&path)
                .map_or((None, false), |f| (f.level, f.stopped));
            if level.is_none() && !stopped {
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
            if state == "disconnected" {
                f.stopped = false;
            }
        }
        if state == "connecting" {
            Status::Connecting { ssid: ssid() }
        } else {
            Status::Disconnected
        }
    }

    /// Keeps a new station from auto-connecting while another station is
    /// online, unless `[adapters] auto-connect-all` allows it: telling
    /// iwd to disconnect also stops it auto-connecting that station until
    /// the user connects it, so it never joins a network by itself, and a
    /// link made by hand later stays.
    fn hold_back_new(&self, stations: &[gio::DBusProxy]) {
        let now = Instant::now();
        let states: Vec<String> = stations
            .iter()
            .map(|s| prop_str(s, "State").unwrap_or_default())
            .collect();
        let paths: Vec<String> = stations
            .iter()
            .map(|s| s.object_path().to_string())
            .collect();
        let names: Vec<String> = paths
            .iter()
            .map(|path| {
                self.proxy(path, shared::IFACE_DEVICE)
                    .and_then(|d| prop_str(&d, "Name"))
                    .unwrap_or_else(|| path.clone())
            })
            .collect();
        let networks: Vec<Option<String>> = stations
            .iter()
            .zip(&states)
            .map(|(s, state)| {
                if shared::is_connected(state) {
                    self.network_key(s)
                } else {
                    None
                }
            })
            .collect();
        let stop = {
            let mut followed = self.followed.borrow_mut();
            let candidates: Vec<Candidate> = paths
                .iter()
                .zip(&names)
                .zip(&networks)
                .map(|((path, name), network)| {
                    let f = followed.get(path);
                    let pending = f.is_some_and(|f| f.pending);
                    Candidate {
                        rank: rank(path, on_usb(name)),
                        network: if pending { None } else { network.as_deref() },
                        new: pending
                            || f.and_then(|f| f.new_until)
                                .is_some_and(|until| now <= until),
                        stopped: f.is_some_and(|f| f.stopped),
                    }
                })
                .collect();
            let stop = if config::auto_connect_all() {
                Vec::new()
            } else {
                to_stop(&candidates)
            };
            let mut ready = Vec::new();
            for (i, path) in paths.iter().enumerate() {
                let Some(f) = followed.get_mut(path) else {
                    continue;
                };
                let busy = is_busy(&states[i]);
                if !stop.contains(&i) {
                    // Nothing left to give way to.
                    if !busy {
                        f.pending = false;
                    }
                } else if busy {
                    f.pending = true;
                } else {
                    // A stopped station is done with.
                    f.pending = false;
                    f.new_until = None;
                    f.stopped = true;
                    ready.push(i);
                }
            }
            ready
        };
        for i in stop {
            let name = &names[i];
            log!(
                "{name}: another adapter is online, so {name} waits for you to pick \
                 a network (set [adapters] auto-connect-all = yes to change this)"
            );
            let name = name.clone();
            shared::call(
                &stations[i],
                "Disconnect",
                None,
                DEFAULT_TIMEOUT,
                move |result| {
                    if let Err(e) = result {
                        log!("{name}: Disconnect failed: {e}");
                    }
                },
            );
        }
    }

    /// What identifies the network a station is linked to: its saved
    /// profile, as both links use the same one, or else its name.
    fn network_key(&self, station: &gio::DBusProxy) -> Option<String> {
        let network = self.proxy(
            &prop_str(station, "ConnectedNetwork")?,
            shared::IFACE_NETWORK,
        )?;
        prop_str(&network, "KnownNetwork").or_else(|| prop_str(&network, "Name"))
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

/// Where a station comes in the tie-break between new stations, lowest
/// first: built in before USB, then by iwd's adapter and interface numbers.
type Rank = (bool, u32, u32);

fn rank(path: &str, on_usb: bool) -> Rank {
    // A station's path is /net/connman/iwd/<adapter>/<interface>.
    let mut numbers = path
        .rsplit('/')
        .take(2)
        .map(|n| n.parse().unwrap_or(u32::MAX));
    let interface = numbers.next().unwrap_or(u32::MAX);
    let adapter = numbers.next().unwrap_or(u32::MAX);
    (on_usb, adapter, interface)
}

/// Whether the interface's hardware is on USB, so plugged in rather than
/// built in.
fn on_usb(interface: &str) -> bool {
    // The fake iwd's interface names may be real ones on the test machine.
    if cfg!(test) || interface.is_empty() || interface.contains('/') || interface.starts_with('.') {
        return false;
    }
    std::fs::read_link(format!("/sys/class/net/{interface}/device/subsystem"))
        .is_ok_and(|bus| bus.file_name().is_some_and(|n| n == "usb"))
}

/// In the middle of joining or leaving a network: iwd is not to be
/// interrupted then.
fn is_busy(state: &str) -> bool {
    matches!(state, "connecting" | "disconnecting")
}

/// A station, for [`to_stop`].
#[derive(Clone, Copy)]
struct Candidate<'a> {
    rank: Rank,
    /// The network it is linked to, if it is.
    network: Option<&'a str>,
    /// It appeared within the auto-connect window and hasn't been judged.
    new: bool,
    /// Told to stop, and not yet back to idle: not online.
    stopped: bool,
}

/// Which `stations` to stop auto-connecting: each new one while another is
/// online, unless it is already linked to a network of its own. Another
/// new station only counts if it ranks first (the built-in card), so a USB
/// adapter that links up first doesn't keep the built-in card offline;
/// once that links too, the USB one is stopped, as it is on the same
/// network or is new beside an online card. A station being stopped
/// doesn't count, so the first-ranked link always stays.
fn to_stop(stations: &[Candidate]) -> Vec<usize> {
    (0..stations.len())
        .filter(|&i| {
            let me = &stations[i];
            me.new
                && !me.stopped
                && stations.iter().enumerate().any(|(j, other)| {
                    j != i
                        && !other.stopped
                        && other.network.is_some()
                        && (!other.new || other.rank < me.rank)
                        && (me.network.is_none() || other.network == me.network)
                })
        })
        .collect()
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
            if let Err(e) = result
                && !already_registered(&e)
            {
                log!("Signal level agent not registered for {path}: {e}");
            }
        },
    );
}

/// Whether a refused registration means iwd still has ours from before,
/// as when it keeps a station's agent through a radio switched off and on.
fn already_registered(error: &glib::Error) -> bool {
    gio::DBusError::remote_error(error).as_deref() == Some("net.connman.iwd.AlreadyExists")
}

/// Against a fake iwd on a private bus (see the `mock-iwd` crate).
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use gio::glib;
    use gio::prelude::*;
    use mock_iwd::{ADAPTER, CAFE, DEVICE, HOME, MockIwd, run_until, with_context};

    use super::{Candidate, Monitor, already_registered, rank, to_stop};
    use crate::status::{Status, Summary};

    const BUILT_IN: &str = "/net/connman/iwd/0/3";
    const USB: &str = "/net/connman/iwd/1/5";
    const USB2: &str = "/net/connman/iwd/2/7";

    /// The built-in card found after the USB adapters, as at a boot where
    /// they were quicker.
    const BUILT_IN_LATE: &str = "/net/connman/iwd/2/14";

    fn station<'a>(path: &'a str, network: Option<&'a str>, new: bool) -> Candidate<'a> {
        let built_in = path == BUILT_IN || path == BUILT_IN_LATE;
        Candidate {
            rank: rank(path, !built_in),
            network,
            new,
            stopped: false,
        }
    }

    fn stopped(c: Candidate) -> Candidate {
        Candidate { stopped: true, ..c }
    }

    #[test]
    fn a_new_adapter_waits_while_another_is_online() {
        // Plugged in beside the online built-in card: held back at once.
        assert_eq!(
            to_stop(&[
                station(BUILT_IN, Some("home"), false),
                station(USB, None, true)
            ]),
            [1]
        );
        // With nothing online, it may auto-connect.
        assert_eq!(
            to_stop(&[station(BUILT_IN, None, false), station(USB, None, true)]),
            Vec::<usize>::new()
        );
        // Already on a network of its own before we saw another online.
        assert_eq!(
            to_stop(&[
                station(BUILT_IN, Some("home"), false),
                station(USB, Some("cafe"), true)
            ]),
            Vec::<usize>::new()
        );
        // Beaten to the same network: it gives way.
        assert_eq!(
            to_stop(&[
                station(BUILT_IN, Some("home"), false),
                station(USB, Some("home"), true)
            ]),
            [1]
        );
        // Not new, such as one connected by hand: never stopped.
        assert_eq!(
            to_stop(&[
                station(BUILT_IN, Some("home"), false),
                station(USB, Some("home"), false)
            ]),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn at_login_the_built_in_card_goes_first() {
        // A USB adapter links up first: the built-in card isn't held back.
        assert_eq!(
            to_stop(&[
                station(BUILT_IN, None, true),
                station(USB, Some("home"), true)
            ]),
            Vec::<usize>::new()
        );
        // Then the built-in card joins the same network: the USB one gives way.
        assert_eq!(
            to_stop(&[
                station(BUILT_IN, Some("home"), true),
                station(USB, Some("home"), true)
            ]),
            [1]
        );
        // The built-in card links first: every other new adapter waits.
        assert_eq!(
            to_stop(&[
                station(BUILT_IN, Some("home"), true),
                station(USB, None, true),
                station(USB2, None, true),
            ]),
            [1, 2]
        );
    }

    #[test]
    fn the_built_in_card_goes_first_whatever_its_number() {
        // Found after the USB adapters, and they link first.
        assert_eq!(
            to_stop(&[
                station(USB, Some("home"), true),
                station(USB2, Some("home"), true),
                station(BUILT_IN_LATE, None, true),
            ]),
            [1]
        );
        // It joins too: both USB adapters give way, it stays.
        assert_eq!(
            to_stop(&[
                station(USB, Some("home"), true),
                station(USB2, Some("home"), true),
                station(BUILT_IN_LATE, Some("home"), true),
            ]),
            [0, 1]
        );
        // Between USB adapters, numbers compare as numbers, not text.
        assert!(rank("/net/connman/iwd/9/20", true) < rank("/net/connman/iwd/10/3", true));
    }

    #[test]
    fn a_station_being_stopped_holds_no_one_back() {
        // Wi-Fi switched on with three adapters: the second USB adapter
        // is being stopped, but still shows its link. The built-in card,
        // mid-connect, and the first USB adapter don't give way to it.
        assert_eq!(
            to_stop(&[
                station(BUILT_IN_LATE, None, true),
                station(USB, Some("home"), true),
                stopped(station(USB2, Some("home"), true)),
            ]),
            Vec::<usize>::new()
        );
        // Whatever happens, the first link stays up.
        assert_eq!(
            to_stop(&[
                stopped(station(USB, Some("home"), true)),
                station(USB2, Some("home"), true),
            ]),
            Vec::<usize>::new()
        );
    }

    const WAIT: Duration = Duration::from_secs(5);

    type Seen = Rc<RefCell<Vec<Status>>>;

    fn watch(iwd: &MockIwd) -> (Monitor, Seen) {
        let seen: Seen = Rc::default();
        let s = Rc::clone(&seen);
        let manager = iwdtray_common::iwd::manager_on(&iwd.connect()).expect("object manager");
        let monitor = Monitor::with_manager(manager, move |summary| {
            s.borrow_mut().push(summary.best.clone());
        })
        .expect("monitor starts");
        (monitor, seen)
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
    fn an_agent_iwd_still_holds_is_no_error() {
        let refusal = |name: &str| gio::DBusError::new_for_dbus_error(name, "refused");
        assert!(already_registered(&refusal(
            "net.connman.iwd.AlreadyExists"
        )));
        assert!(!already_registered(&refusal("net.connman.iwd.NotFound")));
        assert!(!already_registered(&glib::Error::new(
            gio::IOErrorEnum::TimedOut,
            "timed out"
        )));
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

    /// A USB adapter plugged in beside the built-in one: `wlan1`, in
    /// station mode and not connected.
    const USB_ADAPTER: &str = "/net/connman/iwd/1";
    const USB_DEVICE: &str = "/net/connman/iwd/1/5";

    fn plug_in_usb_adapter(iwd: &MockIwd) {
        plug_in_usb_adapter_in(iwd, "disconnected");
    }

    /// Like [`plug_in_usb_adapter`], its station first seen in `state`.
    fn plug_in_usb_adapter_in(iwd: &MockIwd, state: &str) {
        iwd.add_interface(
            USB_ADAPTER,
            "Adapter",
            &[
                ("Powered", true.to_variant()),
                ("Name", "phy1".to_variant()),
            ],
        );
        let adapter = glib::variant::ObjectPath::try_from(USB_ADAPTER).expect("valid path");
        iwd.add_interface(
            USB_DEVICE,
            "Device",
            &[
                ("Name", "wlan1".to_variant()),
                ("Powered", true.to_variant()),
                ("Adapter", adapter.to_variant()),
                ("Mode", "station".to_variant()),
            ],
        );
        iwd.add_interface(
            USB_DEVICE,
            "Station",
            &[
                ("State", state.to_variant()),
                ("Scanning", false.to_variant()),
            ],
        );
    }

    #[test]
    fn lists_every_device_and_shows_the_best_link() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let seen: Rc<RefCell<Vec<Summary>>> = Rc::default();
            let s = Rc::clone(&seen);
            let manager = iwdtray_common::iwd::manager_on(&iwd.connect()).expect("object manager");
            let _monitor = Monitor::with_manager(manager, move |summary| {
                s.borrow_mut().push(summary.clone());
            })
            .expect("monitor starts");
            let last = || seen.borrow().last().cloned();
            assert!(run_until(ctx, WAIT, || last()
                .is_some_and(|s| s.best == connected(Some(0)))));

            plug_in_usb_adapter(&iwd);
            assert!(
                run_until(ctx, WAIT, || last().is_some_and(|s| s.devices.len() == 2)),
                "got {:?}",
                last()
            );
            let summary = last().expect("a summary");
            // The built-in card keeps the icon: it has the only link.
            assert_eq!(summary.best, connected(Some(0)));
            assert_eq!(
                summary.tooltip(),
                ["wlan0: Connected to Lighthouse", "wlan1: Not connected"]
            );

            // The built-in card drops its link and the USB one joins: the
            // icon follows the USB adapter.
            iwd.set(DEVICE, "Station", "State", "disconnected");
            iwd.set(
                USB_DEVICE,
                "Station",
                "ConnectedNetwork",
                glib::variant::ObjectPath::try_from(HOME).expect("valid path"),
            );
            iwd.set(USB_DEVICE, "Station", "State", "connected");
            assert!(
                run_until(ctx, WAIT, || last().is_some_and(|s| matches!(
                    s.best,
                    Status::Connected { .. }
                ) && s.devices[0].1
                    == Status::Disconnected)),
                "got {:?}",
                last()
            );

            // Unplugged: back to one device and its full sentence.
            iwd.remove_interface(USB_DEVICE, "Station");
            iwd.remove_interface(USB_DEVICE, "Device");
            iwd.remove_interface(USB_ADAPTER, "Adapter");
            assert!(
                run_until(ctx, WAIT, || last().is_some_and(|s| s.devices.len() == 1
                    && s.best == Status::Disconnected
                    && s.tooltip() == ["Not connected to any wireless network"])),
                "got {:?}",
                last()
            );
        });
    }

    fn disconnects(iwd: &MockIwd) -> usize {
        iwd.calls()
            .iter()
            .filter(|c| c.starts_with("Station.Disconnect"))
            .count()
    }

    /// The USB adapter's station joins Lighthouse, as iwd's auto-connect
    /// would.
    fn usb_joins_home(iwd: &MockIwd) {
        iwd.set(
            USB_DEVICE,
            "Station",
            "ConnectedNetwork",
            glib::variant::ObjectPath::try_from(HOME).expect("valid path"),
        );
        iwd.set(USB_DEVICE, "Station", "State", "connected");
    }

    #[test]
    fn a_new_adapter_is_held_back_before_it_connects() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, seen) = watch(&iwd);
            assert!(reaches(ctx, &seen, &connected(Some(0))));
            // Plugged in while the built-in card is online: told to stop
            // auto-connecting while still idle.
            plug_in_usb_adapter(&iwd);
            assert!(
                run_until(ctx, WAIT, || disconnects(&iwd) == 1),
                "calls: {:?}",
                iwd.calls()
            );
            // The user then puts it on the same network: that stays.
            usb_joins_home(&iwd);
            run_until(ctx, Duration::from_millis(300), || false);
            assert_eq!(disconnects(&iwd), 1, "calls: {:?}", iwd.calls());
            assert_eq!(seen.borrow().last(), Some(&connected(Some(0))));
        });
    }

    #[test]
    fn a_connecting_adapter_is_held_back_only_once_it_has_connected() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, seen) = watch(&iwd);
            assert!(reaches(ctx, &seen, &connected(Some(0))));
            // Plugged in and already joining: iwd isn't interrupted.
            plug_in_usb_adapter_in(&iwd, "connecting");
            run_until(ctx, Duration::from_millis(300), || false);
            assert_eq!(disconnects(&iwd), 0, "calls: {:?}", iwd.calls());
            // Once joined, it is told to stop, even on a network of its own.
            iwd.set(
                USB_DEVICE,
                "Station",
                "ConnectedNetwork",
                glib::variant::ObjectPath::try_from(CAFE).expect("valid path"),
            );
            iwd.set(USB_DEVICE, "Station", "State", "connected");
            assert!(
                run_until(ctx, WAIT, || disconnects(&iwd) == 1),
                "calls: {:?}",
                iwd.calls()
            );
        });
    }

    #[test]
    fn a_new_adapter_auto_connects_when_nothing_else_is_online() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let (_monitor, seen) = watch(&iwd);
            iwd.set(DEVICE, "Station", "State", "disconnected");
            assert!(reaches(ctx, &seen, &Status::Disconnected));
            plug_in_usb_adapter(&iwd);
            usb_joins_home(&iwd);
            assert!(run_until(ctx, WAIT, || matches!(
                seen.borrow().last(),
                Some(Status::Connected { .. })
            )));
            run_until(ctx, Duration::from_millis(300), || false);
            assert_eq!(disconnects(&iwd), 0, "calls: {:?}", iwd.calls());
        });
    }

    #[test]
    fn links_that_were_there_first_are_left_alone() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            // Both adapters already on Lighthouse when the tray starts.
            plug_in_usb_adapter(&iwd);
            usb_joins_home(&iwd);
            let (_monitor, seen) = watch(&iwd);
            assert!(reaches(ctx, &seen, &connected(Some(0))));
            // A change later (signal) doesn't make either link new.
            iwd.set(DEVICE, "Station", "Scanning", true);
            run_until(ctx, Duration::from_millis(300), || false);
            assert_eq!(disconnects(&iwd), 0, "calls: {:?}", iwd.calls());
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
}
