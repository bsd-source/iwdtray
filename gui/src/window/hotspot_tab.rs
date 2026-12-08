//! The Hotspot tab's fields and its Start and Stop buttons.

use std::rc::Rc;

use gtk::prelude::*;
use zeroize::Zeroizing;

use super::{Console, confirm};
use crate::{actions, hotspot, iwd};

impl Console {
    pub(super) fn connect_hotspot(self: &Rc<Self>) {
        let page = &self.ui.table.hotspot;
        let weak = Rc::downgrade(self);
        page.name.connect_changed(move |_| {
            if let Some(c) = weak.upgrade() {
                c.update_actions();
            }
        });
        let weak = Rc::downgrade(self);
        page.password.connect_changed(move |_| {
            if let Some(c) = weak.upgrade() {
                c.update_actions();
            }
        });
        let weak = Rc::downgrade(self);
        self.ui.actions.start.connect_clicked(move |_| {
            if let Some(c) = weak.upgrade() {
                c.confirm_hotspot();
            }
        });
        let weak = Rc::downgrade(self);
        self.ui.actions.stop.connect_clicked(move |_| {
            if let Some(c) = weak.upgrade() {
                c.stop_hotspot();
            }
        });
    }

    /// Starting a hotspot drops the current Wi-Fi connection, so ask first
    /// while connected; with nothing to lose, start straight away.
    fn confirm_hotspot(self: &Rc<Self>) {
        if self.connected_station.borrow().is_none() {
            return self.start_hotspot();
        }
        // Non-breaking hyphens (U+2011) keep "Wi-Fi" on one line.
        let network = self.ui.tele.ssid.text();
        let device = self.ui.device.text();
        // With another adapter, the hotspot can run there instead.
        let other = if self.ui.picker.is_visible() {
            "\n\nTo stay online, pick another adapter in the title bar and \
             start the hotspot there."
        } else {
            ""
        };
        let weak = Rc::downgrade(self);
        confirm(
            &self.ui.window,
            "Start hotspot?",
            &format!(
                "Starting the hotspot disconnects {device} from {network}.\n\n\
                 iwd can't yet run a hotspot and a Wi\u{2011}Fi connection on the \
                 same card at the same time (station + access point concurrency), \
                 so Wi\u{2011}Fi stays off until you stop the hotspot.{other}"
            ),
            "Start hotspot",
            move || {
                if let Some(c) = weak.upgrade() {
                    c.start_hotspot();
                }
            },
        );
    }

    /// Switches the device to AP mode if needed and starts the hotspot.
    fn start_hotspot(self: &Rc<Self>) {
        let page = &self.ui.table.hotspot;
        let name = page.name.text().to_string();
        // The copy `text()` returns is freed unwiped when this line ends;
        // ours is wiped once iwd has it. GTK wipes the entry's own buffer
        // when the hotspot starts and the field is emptied.
        let password = Zeroizing::new(page.password.text().to_string());
        if !iwd::valid_ssid(&name) {
            return;
        }
        if !hotspot::valid_password(&password) {
            self.set_status(
                "Use only plain letters, digits and symbols in the password.",
                true,
            );
            return;
        }
        let Some(device) = self.device() else {
            return;
        };
        let progress = self.set_status(&format!("Starting hotspot {name}…"), false);
        let weak = Rc::downgrade(self);
        actions::start_hotspot(
            &self.manager,
            &device.object_path(),
            name,
            password,
            move |r| {
                if let Some(c) = weak.upgrade() {
                    // Kept after a failure, so the user can just try again.
                    if r.is_ok() {
                        c.ui.table.hotspot.password.set_text("");
                    }
                    c.report(Some(progress), r, None);
                    c.queue_refresh();
                }
            },
        );
    }

    /// Stops the hotspot and returns the device to station mode, where iwd
    /// reconnects to a saved network by itself.
    fn stop_hotspot(self: &Rc<Self>) {
        let Some(device) = self.device() else {
            return;
        };
        self.set_status("Stopping the hotspot…", false);
        let weak = Rc::downgrade(self);
        actions::stop_hotspot(&self.manager, &device.object_path(), move |r| {
            if let Some(c) = weak.upgrade() {
                c.report(None, r, Some("Back on Wi-Fi."));
                c.queue_refresh();
            }
        });
    }
}
