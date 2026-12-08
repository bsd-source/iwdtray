//! Dark or light, the style menu, and the Custom colours editor.

use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use super::Console;
use crate::{config, custom, style};

impl Console {
    pub(super) fn connect_style_menu(self: &Rc<Self>) {
        let menu = &self.ui.styles;
        for dark in [false, true] {
            for (index, button) in menu.radios[style::kind(dark)].iter().enumerate() {
                let weak = Rc::downgrade(self);
                button.connect_toggled(move |b| {
                    if let Some(c) = weak.upgrade()
                        && b.is_active()
                        && !c.syncing_theme.get()
                    {
                        c.pick_style(dark, index);
                    }
                });
            }
        }
        for dark in [false, true] {
            let edit = &menu.edit[style::kind(dark)];
            let weak = Rc::downgrade(self);
            edit.connect_clicked(move |_| {
                if let Some(c) = weak.upgrade() {
                    c.edit_custom(dark);
                }
            });
        }
    }

    /// Shows Custom and opens its colours window. Changes show here live.
    /// Save keeps the colours and the choice of Custom; Cancel puts back
    /// the saved colours and the style picked before. Nothing is saved
    /// until Save.
    fn edit_custom(self: &Rc<Self>, dark: bool) {
        self.ui.styles.popover.popdown();
        let Some(custom) = style::find(dark, "custom") else {
            return;
        };
        let kind = style::kind(dark);
        let before = self.style[kind].replace(custom);
        let saved = self.custom[kind].get();
        self.apply_theme();

        let preview = {
            let weak = Rc::downgrade(self);
            move |p| {
                if let Some(c) = weak.upgrade() {
                    c.custom[kind].set(p);
                    c.queue_theme();
                }
            }
        };
        let weak = Rc::downgrade(self);
        let done = Box::new(move |keep: Option<style::Palette>| {
            let Some(c) = weak.upgrade() else { return };
            if let Some(p) = keep {
                let style = (before != custom).then_some(custom);
                config::save_custom(dark, style, &saved, &p);
                c.custom[kind].set(p);
            } else {
                c.style[kind].set(before);
                c.custom[kind].set(saved);
            }
            c.apply_theme();
        });
        let defaults = style::default_palette(dark);
        custom::open(&self.ui.window, dark, saved, defaults, preview, done);
    }

    /// Remembers the style for its kind. The menu only offers styles of the
    /// kind showing, so the choice shows at once.
    fn pick_style(&self, dark: bool, index: usize) {
        self.style[style::kind(dark)].set(index);
        config::save_style(dark, index);
        self.apply_theme();
    }

    /// Calls `apply_theme` once the main loop is free, once however many
    /// changes come first (a slider being dragged sends many).
    fn queue_theme(self: &Rc<Self>) {
        if self.theme_queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(c) = weak.upgrade() {
                c.theme_queued.set(false);
                c.apply_theme();
            }
        });
    }

    /// Loads the current palette, points the toggle at the other kind, and
    /// shows the current choices in the style menu.
    pub(super) fn apply_theme(&self) {
        let dark = self.dark.get();
        let kind = style::kind(dark);
        let palette = style::resolve(dark, self.style[kind].get(), self.custom[kind].get());
        style::apply(&self.css, &palette, dark);

        self.syncing_theme.set(true);
        let menu = &self.ui.styles;
        for (k, (radios, group)) in menu.radios.iter().zip(&menu.groups).enumerate() {
            if let Some(b) = radios.get(self.style[k].get()) {
                b.set_active(true);
            }
            group.set_visible(k == kind);
        }
        self.syncing_theme.set(false);

        let theme = &self.ui.theme;
        if dark {
            theme.set_icon_name("weather-clear-symbolic");
            theme.set_tooltip_text(Some("Light"));
        } else {
            theme.set_icon_name("weather-clear-night-symbolic");
            theme.set_tooltip_text(Some("Dark"));
        }
    }
}
