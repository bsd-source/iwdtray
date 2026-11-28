//! The Custom colours window: every colour of the Custom style, each with
//! a colour box (which opens GTK's colour picker) and hue, saturation and
//! lightness sliders.
//!
//! Widget callbacks hold weak references to what they change, so closing
//! the window frees it and everything in it.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use gtk::glib;
use gtk::prelude::*;

use crate::style::{Palette, Rgb};
use crate::widgets::label;

/// What the window reports, once, when it closes: the colours to keep, or
/// `None` if the user canceled.
pub type Done = Box<dyn FnOnce(Option<Palette>)>;

/// Called with the index of the colour that changed and its new value.
type Changed = Rc<dyn Fn(usize, Rgb)>;

/// Opens the editor over `parent`, starting from `start`. `preview` gets
/// the colours on every change, for the main window to show them live
/// (the editor itself keeps `defaults`' colours); `done` is called once,
/// when it closes.
pub fn open(
    parent: &impl IsA<gtk::Window>,
    dark: bool,
    start: Palette,
    defaults: Palette,
    preview: impl Fn(Palette) + 'static,
    done: Done,
) {
    let window = gtk::Window::builder()
        .title(if dark {
            "Custom dark colours"
        } else {
            "Custom light colours"
        })
        .transient_for(parent)
        .modal(true)
        .default_width(380)
        .default_height(520)
        .build();
    window.add_css_class("console");
    window.add_css_class("custom-editor");

    let look = Rc::new(Look::install(defaults, start));
    let colors = Rc::new(Cell::new(start));
    let on_change: Changed = {
        let (look, colors) = (Rc::clone(&look), Rc::clone(&colors));
        Rc::new(move |index, rgb| {
            let mut p = colors.get();
            *p.named()[index].2 = rgb;
            colors.set(p);
            look.queue(p);
            preview(p);
        })
    };

    let list = gtk::Box::new(gtk::Orientation::Vertical, 14);
    list.add_css_class("custom-rows");
    let mut p = start;
    let rows: Rc<[Rc<Row>]> = p
        .named()
        .into_iter()
        .enumerate()
        .map(|(index, (key, _, color))| {
            let row = Row::new(key, *color, index, Rc::clone(&on_change));
            list.append(&row.root);
            row
        })
        .collect();

    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    let (bar, [reset, cancel, save]) = button_bar(dark);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&scroll);
    root.append(&bar);
    window.set_child(Some(&root));
    window.set_default_widget(Some(&save));

    reset.connect_clicked(move |_| {
        let mut d = defaults;
        for (row, (_, _, c)) in rows.iter().zip(d.named()) {
            row.set(*c);
        }
    });

    // Taken by whichever reports first: Save, Cancel, or closing.
    let done = Rc::new(Cell::new(Some(done)));
    let report = move |keep: Option<Palette>| {
        if let Some(done) = done.take() {
            done(keep);
        }
    };
    let finish = {
        let (window, report) = (window.downgrade(), report.clone());
        move |keep: Option<Palette>| {
            report(keep);
            if let Some(w) = window.upgrade() {
                w.close();
            }
        }
    };
    cancel.connect_clicked({
        let finish = finish.clone();
        move |_| finish(None)
    });
    save.connect_clicked(move |_| finish(Some(colors.get())));
    // Closing the window any other way cancels.
    window.connect_close_request(move |_| {
        report(None);
        look.remove();
        glib::Propagation::Proceed
    });
    window.present();
}

/// Reset at the left, Cancel and Save at the right.
fn button_bar(dark: bool) -> (gtk::Box, [gtk::Button; 3]) {
    let reset = gtk::Button::with_label("Reset");
    reset.set_tooltip_text(Some(if dark {
        "Back to Midnight's colours"
    } else {
        "Back to Light's colours"
    }));
    let cancel = gtk::Button::with_label("Cancel");
    let save = gtk::Button::with_label("Save");
    for b in [&reset, &cancel, &save] {
        b.add_css_class("action");
    }
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.add_css_class("actions");
    bar.append(&reset);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    bar.append(&spacer);
    bar.append(&cancel);
    bar.append(&save);
    (bar, [reset, cancel, save])
}

/// The editor's stylesheet: custom.css in the fixed colours, then each
/// row's slider knobs in that row's colour. Above the main window's
/// stylesheet, so it wins over the live colours.
struct Look {
    provider: gtk::CssProvider,
    fixed: String,
    /// Colours waiting for the main loop to show them; many changes (a
    /// slider being dragged) make one reload.
    pending: Cell<Option<Palette>>,
}

impl Look {
    fn install(fixed: Palette, colors: Palette) -> Self {
        let provider = gtk::CssProvider::new();
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
        let look = Self {
            provider,
            fixed: editor_css(fixed),
            pending: Cell::new(None),
        };
        look.show(colors);
        look
    }

    /// Colours the knobs in `colors` once the main loop is free.
    fn queue(self: &Rc<Self>, colors: Palette) {
        if self.pending.replace(Some(colors)).is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(look) = weak.upgrade()
                && let Some(colors) = look.pending.take()
            {
                look.show(colors);
            }
        });
    }

    /// Colours the knobs in `colors`.
    fn show(&self, colors: Palette) {
        self.provider
            .load_from_string(&format!("{}{}", self.fixed, knob_css(colors)));
    }

    fn remove(&self) {
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

/// custom.css with every `@k_` colour name replaced by `p`'s colour.
fn editor_css(mut p: Palette) -> String {
    let mut css = include_str!("custom.css").to_owned();
    for (_, name, c) in p.named() {
        css = css.replace(&format!("@k_{name}"), &c.to_string());
    }
    css
}

/// Rules giving each row's slider knobs that row's colour.
fn knob_css(mut palette: Palette) -> String {
    palette
        .named()
        .map(|(key, _, c)| {
            format!(".custom-editor .custom-{key} scale slider {{ background-color: {c}; }}\n")
        })
        .concat()
}

/// One colour: its colour box and name, then its three sliders.
struct Row {
    root: gtk::Box,
    swatch: Swatch,
    hue: gtk::Scale,
    sat: gtk::Scale,
    light: gtk::Scale,
    /// Set while `show` moves the sliders, so they don't report it.
    setting: Cell<bool>,
    /// This colour's place in the palette, for `on_change`.
    index: usize,
    on_change: Changed,
}

impl Row {
    fn new(key: &str, color: Rgb, index: usize, on_change: Changed) -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 2);
        // For `knob_css`.
        root.add_css_class(&format!("custom-{key}"));
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let swatch = Swatch::new(key);
        head.append(&swatch.button);
        head.append(&label(&key.to_uppercase(), "readout-label"));
        root.append(&head);

        let slider = |name: &str, max: f64| {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&label(name, "custom-slider-name"));
            let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, max, 1.0);
            scale.set_hexpand(true);
            scale.set_draw_value(false);
            line.append(&scale);
            root.append(&line);
            scale
        };
        let hue = slider("Hue", 360.0);
        let sat = slider("Saturation", 100.0);
        let light = slider("Lightness", 100.0);
        let row = Rc::new(Self {
            root,
            swatch,
            hue,
            sat,
            light,
            setting: Cell::new(false),
            index,
            on_change,
        });
        row.show(color);

        for scale in [&row.hue, &row.sat, &row.light] {
            let weak = Rc::downgrade(&row);
            scale.connect_value_changed(move |_| {
                if let Some(r) = weak.upgrade() {
                    r.slid();
                }
            });
        }
        // A colour picked from the colour box's palette moves the sliders.
        let weak: Weak<Self> = Rc::downgrade(&row);
        row.swatch.button.connect_rgba_notify(move |b| {
            if let Some(r) = weak.upgrade()
                && !r.swatch.setting.get()
            {
                r.set(Rgb::from(b.rgba()));
            }
        });
        row
    }

    /// Shows `color` and reports it, exactly rather than rebuilt from the
    /// sliders' positions.
    fn set(&self, color: Rgb) {
        self.show(color);
        (self.on_change)(self.index, color);
    }

    /// Moves the sliders and colour box to `color` without reporting it.
    fn show(&self, color: Rgb) {
        let (h, s, l) = to_hsl(color);
        self.setting.set(true);
        self.hue.set_value(h);
        self.sat.set_value(s * 100.0);
        self.light.set_value(l * 100.0);
        self.setting.set(false);
        self.swatch.show(color);
    }

    /// A slider moved: the colour box follows, and the colour is reported.
    fn slid(&self) {
        if self.setting.get() {
            return;
        }
        let color = from_hsl(
            self.hue.value(),
            self.sat.value() / 100.0,
            self.light.value() / 100.0,
        );
        self.swatch.show(color);
        (self.on_change)(self.index, color);
    }
}

/// A box filled with one colour; clicking it opens GTK's colour picker,
/// with a palette of colours and a custom colour editor.
struct Swatch {
    button: gtk::ColorDialogButton,
    /// Set while `show` changes the colour, so it isn't reported back.
    setting: Cell<bool>,
}

impl Swatch {
    fn new(key: &str) -> Self {
        let dialog = gtk::ColorDialog::builder()
            .title(format!("Pick the {} colour", key.replace('-', " ")))
            .modal(true)
            .with_alpha(false)
            .build();
        let button = gtk::ColorDialogButton::new(Some(dialog));
        button.add_css_class("swatch");
        button.set_valign(gtk::Align::Center);
        button.set_tooltip_text(Some("Pick from a palette"));
        Self {
            button,
            setting: Cell::new(false),
        }
    }

    fn show(&self, color: Rgb) {
        self.setting.set(true);
        self.button.set_rgba(&color.into());
        self.setting.set(false);
    }
}

/// A colour from hue (degrees), saturation and lightness (0 to 1).
fn from_hsl(hue: f64, sat: f64, light: f64) -> Rgb {
    let chroma = (1.0 - (2.0 * light - 1.0).abs()) * sat;
    let sector = hue.rem_euclid(360.0) / 60.0;
    let second = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
    let (red, green, blue) = match sector {
        v if v < 1.0 => (chroma, second, 0.0),
        v if v < 2.0 => (second, chroma, 0.0),
        v if v < 3.0 => (0.0, chroma, second),
        v if v < 4.0 => (0.0, second, chroma),
        v if v < 5.0 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };
    let base = light - chroma / 2.0;
    // Each channel is clamped to 0..=255 first, so the cast is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = |v: f64| ((v + base).clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb(byte(red), byte(green), byte(blue))
}

/// A colour's hue (degrees), saturation and lightness (0 to 1).
fn to_hsl(Rgb(r, g, b): Rgb) -> (f64, f64, f64) {
    let [red, green, blue] = [r, g, b].map(|v| f64::from(v) / 255.0);
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let light = f64::midpoint(max, min);
    let chroma = max - min;
    if chroma == 0.0 {
        return (0.0, 0.0, light);
    }
    let sat = chroma / (1.0 - (2.0 * light - 1.0).abs());
    let hue = if (max - red).abs() < f64::EPSILON {
        ((green - blue) / chroma).rem_euclid(6.0)
    } else if (max - green).abs() < f64::EPSILON {
        (blue - red) / chroma + 2.0
    } else {
        (red - green) / chroma + 4.0
    };
    (hue * 60.0, sat, light)
}

#[cfg(test)]
mod tests {
    use super::{editor_css, from_hsl, knob_css, to_hsl};
    use crate::style::{self, Rgb};

    #[test]
    fn hsl_gives_known_colours() {
        assert_eq!(from_hsl(0.0, 1.0, 0.5), Rgb(255, 0, 0));
        assert_eq!(from_hsl(120.0, 1.0, 0.5), Rgb(0, 255, 0));
        assert_eq!(from_hsl(240.0, 1.0, 0.25), Rgb(0, 0, 128));
        assert_eq!(from_hsl(200.0, 0.0, 1.0), Rgb(255, 255, 255));
        assert_eq!(to_hsl(Rgb(255, 0, 0)), (0.0, 1.0, 0.5));
        assert_eq!(to_hsl(Rgb(128, 128, 128)).1, 0.0);
    }

    #[test]
    fn the_editor_keeps_its_own_colours() {
        let css = editor_css(style::LIGHT);
        // Light's background and buttons, whatever is being edited.
        assert!(css.contains("window.custom-editor { background: #f7f9fc;"));
        assert!(css.contains("color: #0a6fb0;"));
        assert!(!css.contains("@k_"), "a live colour is left");
    }

    #[test]
    fn every_knob_gets_its_rows_colour() {
        let css = knob_css(style::DARK);
        for line in [
            ".custom-editor .custom-background scale slider { background-color: #0c1118; }",
            ".custom-editor .custom-signal-dots scale slider { background-color: #39ff14; }",
        ] {
            assert!(css.contains(line), "{line}");
        }
        assert_eq!(css.lines().count(), 12);
    }

    #[test]
    fn every_style_colour_survives_the_sliders() {
        let mut all = Vec::new();
        for s in style::DARK_STYLES.iter().chain(&style::LIGHT_STYLES) {
            if let Some(mut p) = s.palette() {
                all.extend(p.named().map(|(_, _, c)| *c));
            }
        }
        for c in all {
            let (h, s, l) = to_hsl(c);
            assert_eq!(from_hsl(h, s, l), c, "{c:?}");
        }
    }
}
