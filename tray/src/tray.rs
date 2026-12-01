//! Ties iwd's status, the configured colours and the icon theme to the tray:
//! an icon per wireless device, or one icon saying why there is none.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gio::glib;
use gio::prelude::*;

use crate::config::Colors;
use crate::icons::Colorizer;
use crate::iwd::Entry;
use crate::sni::StatusNotifierItem;

/// Runs when an icon is clicked, with the device it shows (`None` for the
/// icon shown without any device).
type OnActivate = Rc<dyn Fn(Option<&str>)>;

pub struct Tray {
    /// The session bus, which each icon connects to on its own.
    address: String,
    on_activate: OnActivate,
    colors: RefCell<Colors>,
    colorizer: RefCell<Colorizer>,
    theme: RefCell<String>,
    /// One per entry the monitor last sent, in its order.
    items: RefCell<Vec<Item>>,
    /// Set while a colour reload waits for the main loop.
    reload_queued: Cell<bool>,
}

struct Item {
    entry: Entry,
    sni: StatusNotifierItem,
}

impl Item {
    /// The device path the item stands for; `None` for the no-device icon.
    fn key(&self) -> Option<&str> {
        key(&self.entry)
    }
}

fn key(entry: &Entry) -> Option<&str> {
    entry.device.as_ref().map(|(path, _)| path.as_str())
}

impl Tray {
    /// A tray on the session bus at `address`, in the configured colours.
    /// Icons appear with the first [`Tray::show`].
    pub fn new(address: &str, theme: String, on_activate: impl Fn(Option<&str>) + 'static) -> Self {
        Self::with_parts(
            address,
            theme,
            Colors::load(),
            Colorizer::new(),
            on_activate,
        )
    }

    fn with_parts(
        address: &str,
        theme: String,
        colors: Colors,
        colorizer: Colorizer,
        on_activate: impl Fn(Option<&str>) + 'static,
    ) -> Self {
        Self {
            address: address.to_owned(),
            on_activate: Rc::new(on_activate),
            colors: RefCell::new(colors),
            colorizer: RefCell::new(colorizer),
            theme: RefCell::new(theme),
            items: RefCell::default(),
            reload_queued: Cell::new(false),
        }
    }

    /// Shows `entries`: icons for new devices appear, those for devices
    /// that went away disappear, and the rest are updated in place.
    pub fn show(&self, entries: &[Entry]) {
        {
            let mut old = self.items.borrow_mut();
            let mut items = Vec::with_capacity(entries.len());
            for entry in entries {
                let kept = old
                    .iter()
                    .position(|item| item.key() == key(entry))
                    .map(|i| old.swap_remove(i));
                let item = match kept {
                    Some(mut item) => {
                        item.entry = entry.clone();
                        Some(item)
                    }
                    None => self.new_item(entry),
                };
                items.extend(item);
            }
            // What is left in `old` is dropped here, removing those icons.
            *old = items;
        }
        self.render();
    }

    fn new_item(&self, entry: &Entry) -> Option<Item> {
        let connection = gio::DBusConnection::for_address_sync(
            &self.address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            gio::Cancellable::NONE,
        )
        .inspect_err(|e| eprintln!("Cannot connect a tray icon to the session bus: {e}"))
        .ok()?;
        let id = match &entry.device {
            Some((_, name)) => format!("iwdtray-{name}"),
            None => "iwdtray".to_owned(),
        };
        let on_activate = Rc::clone(&self.on_activate);
        let device = key(entry).map(str::to_owned);
        let dir = self.colorizer.borrow().dir().to_string_lossy().into_owned();
        let sni = StatusNotifierItem::new(&connection, &id, &dir, move || {
            on_activate(device.as_deref());
        })
        .inspect_err(|e| eprintln!("Failed to create tray item: {e}"))
        .ok()?;
        Some(Item {
            entry: entry.clone(),
            sni,
        })
    }

    pub fn set_theme(&self, theme: String) {
        if *self.theme.borrow() != theme {
            *self.theme.borrow_mut() = theme;
            self.render();
        }
    }

    /// Reads `[tray colors]` again once the main loop is free (a save can
    /// report several file changes), and redraws if they changed.
    pub fn queue_reload(self: &Rc<Self>) {
        if self.reload_queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(tray) = weak.upgrade() else { return };
            tray.reload_queued.set(false);
            let colors = Colors::load();
            if *tray.colors.borrow() != colors {
                *tray.colors.borrow_mut() = colors;
                tray.render();
            }
        });
    }

    fn render(&self) {
        let items = self.items.borrow();
        // With more than one icon, each says which device it is for.
        let named = items.len() > 1;
        let colors = self.colors.borrow();
        for item in items.iter() {
            let status = &item.entry.status;
            let base = status.icon_name();
            let icon = status
                .color(&colors)
                .and_then(|color| {
                    self.colorizer
                        .borrow_mut()
                        .colored(&self.theme.borrow(), base, color)
                })
                .unwrap_or_else(|| base.to_owned());
            let title = match &item.entry.device {
                Some((_, name)) if named => format!("{name}: {}", status.title()),
                _ => status.title(),
            };
            item.sni.set(icon, title);
        }
    }
}

/// Calls `tray.queue_reload` whenever a settings file changes, for as long
/// as the returned monitors are kept.
pub fn watch_settings(tray: &Rc<Tray>) -> Vec<gio::FileMonitor> {
    iwdtray_common::config::paths()
        .iter()
        .filter_map(|path| {
            let monitor = gio::File::for_path(path)
                .monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
                .inspect_err(|e| eprintln!("Cannot watch {}: {e}", path.display()))
                .ok()?;
            let weak = Rc::downgrade(tray);
            monitor.connect_changed(move |_, _, _, _| {
                if let Some(tray) = weak.upgrade() {
                    tray.queue_reload();
                }
            });
            Some(monitor)
        })
        .collect()
}

/// On a private bus (from the `mock-iwd` crate, whose fake iwd isn't used
/// here), looking at the icons as a tray host would: by their bus names.
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use gio::glib;
    use gio::prelude::*;
    use mock_iwd::{MockIwd, run_until, wait_for, with_context};

    use super::Tray;
    use crate::config::Colors;
    use crate::icons::Colorizer;
    use crate::iwd::Entry;
    use crate::status::Status;

    const WAIT: Duration = Duration::from_secs(5);

    fn tray(iwd: &MockIwd, clicked: &Rc<RefCell<Vec<Option<String>>>>) -> Tray {
        let clicked = Rc::clone(clicked);
        let scratch =
            std::env::temp_dir().join(format!("iwdtray-test-icons-{}", std::process::id()));
        Tray::with_parts(
            iwd.address(),
            "hicolor".into(),
            Colors::none(),
            Colorizer::in_dir(scratch),
            move |device| clicked.borrow_mut().push(device.map(str::to_owned)),
        )
    }

    fn device(n: u8, status: Status) -> Entry {
        Entry {
            device: Some((
                format!("/net/connman/iwd/{n}/{}", n + 3),
                format!("wlan{n}"),
            )),
            status,
        }
    }

    /// The tray items' bus names, sorted.
    fn items(host: &gio::DBusConnection) -> Vec<String> {
        let names = host
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "ListNames",
                None,
                None,
                gio::DBusCallFlags::NONE,
                -1,
                gio::Cancellable::NONE,
            )
            .expect("ListNames")
            .child_value(0)
            .get::<Vec<String>>()
            .expect("names");
        let mut items: Vec<String> = names
            .into_iter()
            .filter(|n| n.starts_with("org.kde.StatusNotifierItem-"))
            .collect();
        items.sort();
        items
    }

    /// An item's title, asked without blocking: the item answers from this
    /// thread's main context.
    fn title(ctx: &glib::MainContext, host: &gio::DBusConnection, item: &str) -> String {
        let (tx, rx) = std::sync::mpsc::channel();
        host.call(
            Some(item),
            "/StatusNotifierItem",
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&("org.kde.StatusNotifierItem", "Title").to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
            move |result| {
                let _ = tx.send(result);
            },
        );
        wait_for(ctx, WAIT, &rx)
            .expect("an answer")
            .expect("Get Title")
            .child_value(0)
            .as_variant()
            .and_then(|v| v.str().map(str::to_owned))
            .expect("a string")
    }

    #[test]
    fn an_icon_per_device_each_naming_its_device() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let host = iwd.connect();
            let clicked = Rc::default();
            let tray = tray(&iwd, &clicked);

            tray.show(&[device(0, Status::Disconnected)]);
            assert!(run_until(ctx, WAIT, || items(&host).len() == 1));
            // A lone icon doesn't name its device.
            let only = items(&host).remove(0);
            assert_eq!(
                title(ctx, &host, &only),
                "Not connected to any wireless network"
            );

            tray.show(&[
                device(0, Status::Disconnected),
                device(1, Status::AccessPoint { started: true }),
            ]);
            assert!(run_until(ctx, WAIT, || items(&host).len() == 2));
            let mut titles: Vec<String> =
                items(&host).iter().map(|i| title(ctx, &host, i)).collect();
            titles.sort();
            assert_eq!(
                titles,
                [
                    "wlan0: Not connected to any wireless network",
                    "wlan1: Access point is up"
                ]
            );
            // The first icon is the same one as before, updated in place.
            assert!(items(&host).contains(&only));
        });
    }

    #[test]
    fn an_unplugged_devices_icon_goes_away() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let host = iwd.connect();
            let clicked = Rc::default();
            let tray = tray(&iwd, &clicked);
            tray.show(&[
                device(0, Status::Disconnected),
                device(1, Status::Disconnected),
            ]);
            assert!(run_until(ctx, WAIT, || items(&host).len() == 2));
            tray.show(&[device(0, Status::Disconnected)]);
            assert!(
                run_until(ctx, WAIT, || items(&host).len() == 1),
                "{:?}",
                items(&host)
            );
            // Without devices, one icon says why.
            tray.show(&[Entry {
                device: None,
                status: Status::IwdNotRunning,
            }]);
            assert!(run_until(ctx, WAIT, || {
                let items = items(&host);
                items.len() == 1 && title(ctx, &host, &items[0]) == "iwd is not running"
            }));
        });
    }

    #[test]
    fn a_click_names_the_icons_device() {
        with_context(|ctx| {
            let iwd = MockIwd::start();
            let host = iwd.connect();
            let clicked: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
            let tray = tray(&iwd, &clicked);
            tray.show(&[
                device(0, Status::Disconnected),
                device(1, Status::Disconnected),
            ]);
            assert!(run_until(ctx, WAIT, || items(&host).len() == 2));
            for item in items(&host) {
                host.call(
                    Some(&item),
                    "/StatusNotifierItem",
                    "org.kde.StatusNotifierItem",
                    "Activate",
                    Some(&(0i32, 0i32).to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    -1,
                    gio::Cancellable::NONE,
                    |_| {},
                );
            }
            assert!(run_until(ctx, WAIT, || clicked.borrow().len() == 2));
            let mut got = clicked.borrow().clone();
            got.sort();
            assert_eq!(
                got,
                [
                    Some("/net/connman/iwd/0/3".to_owned()),
                    Some("/net/connman/iwd/1/4".to_owned())
                ]
            );
        });
    }
}
