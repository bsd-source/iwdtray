//! Ties iwd's status, the configured colours and the icon theme to the tray item.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gio::glib;
use gio::prelude::*;

use crate::config::Colors;
use crate::icons::{self, Colorizer};
use crate::sni::StatusNotifierItem;
use crate::status::Summary;

pub struct Tray {
    item: StatusNotifierItem,
    colors: RefCell<Colors>,
    colorizer: RefCell<Colorizer>,
    theme: RefCell<String>,
    summary: RefCell<Option<Summary>>,
    /// Set while a colour reload waits for the main loop.
    reload_queued: Cell<bool>,
}

impl Tray {
    pub fn new(
        session: &gio::DBusConnection,
        on_activate: impl Fn() + 'static,
    ) -> Result<Self, glib::Error> {
        let colorizer = Colorizer::new();
        let item =
            StatusNotifierItem::new(session, &colorizer.dir().to_string_lossy(), on_activate)?;
        Ok(Self {
            item,
            colors: RefCell::new(Colors::load()),
            colorizer: RefCell::new(colorizer),
            theme: RefCell::new(icons::current_theme(session)),
            summary: RefCell::new(None),
            reload_queued: Cell::new(false),
        })
    }

    pub fn show(&self, summary: &Summary) {
        *self.summary.borrow_mut() = Some(summary.clone());
        self.render();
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
        let summary = self.summary.borrow();
        let Some(summary) = summary.as_ref() else {
            return;
        };
        let status = &summary.best;
        let base = status.icon_name();
        let colors = self.colors.borrow();
        let icon = status
            .color(&colors)
            .and_then(|color| {
                self.colorizer
                    .borrow_mut()
                    .colored(&self.theme.borrow(), base, color)
            })
            .unwrap_or_else(|| base.to_owned());
        self.item.set(icon, status.title(), summary.tooltip());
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
                .inspect_err(|e| log!("Cannot watch {}: {e}", path.display()))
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
