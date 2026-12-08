//! Builds the window's widgets, top to bottom.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;

use super::{Actions, LABEL_SEPARATOR, NEARBY_EMPTY, StyleMenu, Table, Tabs, Telemetry, Ui};
use crate::config::WindowConfig;
use crate::widgets::{self, TABLE_GAP, label};
use crate::{format, hidden, hotspot, saved, style};

pub(super) fn build_ui(app: &gtk::Application, config: &WindowConfig) -> Ui {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("iwdtray")
        .default_width(config.width)
        .default_height(config.height)
        // Sized from iwdtray.conf when opened, then fixed: the layout is
        // designed for one size and the list scrolls.
        .resizable(false)
        .build();
    window.add_css_class("console");

    let header = gtk::HeaderBar::new();
    let title = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    title.append(&label("iwdtray", "title"));
    let device = label("", "dev");
    title.append(&device);
    // Filled in, and shown in place of the name, once a second device
    // appears; see `show_devices`. The menu lists each device with its
    // maker; the button shows only the name, at one width for every
    // device, as the window grows to fit a wider button and never shrinks.
    let picker_width = Rc::new(Cell::new(0));
    let picker = gtk::DropDown::builder()
        .valign(gtk::Align::Center)
        .visible(false)
        .factory(&picker_factory(Some(Rc::clone(&picker_width))))
        .list_factory(&picker_factory(None))
        .build();
    picker.add_css_class("device-picker");
    title.append(&picker);
    header.set_title_widget(Some(&title));
    let power = gtk::Switch::builder()
        .valign(gtk::Align::Center)
        .tooltip_text("Wi-Fi on/off")
        .build();
    header.pack_end(&power);
    // Its icon and tooltip follow the theme; see `apply_theme`.
    let theme = gtk::Button::builder().valign(gtk::Align::Center).build();
    theme.add_css_class("theme-toggle");
    header.pack_start(&theme);
    let styles = build_style_menu(&header);
    window.set_titlebar(Some(&header));

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    window.set_child(Some(&root));
    // Tabs go above the connection summary, so they stay put when the
    // readouts hide (every tab but Nearby, and hotspot mode).
    let tabs = build_tabs(&root);
    let tele = build_telemetry(&root);
    let table = build_table(&root);
    let actions = build_actions(&root);
    Ui {
        window,
        device,
        picker,
        picker_width,
        power,
        theme,
        styles,
        tabs,
        tele,
        table,
        actions,
    }
}

/// Rows for the device picker, from its labels ("wlan3 · Realtek"). With
/// `width`, for the button: only the device's name, `width` characters wide.
fn picker_factory(width: Option<Rc<Cell<i32>>>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&gtk::Label::builder().xalign(0.0).build()));
        }
    });
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(label), Some(text)) = (
            item.child().and_downcast::<gtk::Label>(),
            item.item().and_downcast::<gtk::StringObject>(),
        ) else {
            return;
        };
        let text = text.string();
        match &width {
            Some(width) => {
                label.set_text(text.split(LABEL_SEPARATOR).next().unwrap_or_default());
                label.set_width_chars(width.get());
            }
            None => label.set_text(&text),
        }
    });
    factory
}

/// The palette button next to the sun/moon toggle, and its menu: a radio
/// group of styles for each kind, only one of which shows at a time.
fn build_style_menu(header: &gtk::HeaderBar) -> StyleMenu {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    list.add_css_class("style-list");
    let edit = [false, true].map(|dark| {
        let b = gtk::Button::builder()
            .icon_name("document-edit-symbolic")
            .tooltip_text(if dark {
                "Change the custom dark colours"
            } else {
                "Change the custom light colours"
            })
            .valign(gtk::Align::Center)
            .build();
        b.add_css_class("custom-edit");
        b
    });
    let group = |heading: &str, dark: bool| {
        let group = gtk::Box::new(gtk::Orientation::Vertical, 2);
        group.append(&label(heading, "readout-label"));
        let mut buttons: Vec<gtk::CheckButton> = Vec::new();
        for s in style::styles(dark) {
            let button = gtk::CheckButton::with_label(s.name);
            if let Some(first) = buttons.first() {
                button.set_group(Some(first));
            }
            if s.look == style::Look::Custom {
                button.set_tooltip_text(Some("Your own colours, from iwdtray.conf"));
                // The radio, then its edit button to the side.
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                line.append(&button);
                line.append(&edit[style::kind(dark)]);
                group.append(&line);
            } else {
                group.append(&button);
            }
            buttons.push(button);
        }
        list.append(&group);
        (group, buttons)
    };
    let [(light_group, light), (dark_group, dark)] =
        [("LIGHT STYLES", false), ("DARK STYLES", true)]
            .map(|(heading, dark)| group(heading, dark));

    let popover = gtk::Popover::builder().child(&list).build();
    popover.add_css_class("styles");
    let button = gtk::MenuButton::builder()
        .icon_name("color-select-symbolic")
        .tooltip_text("Styles")
        .popover(&popover)
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("theme-toggle");
    header.pack_start(&button);
    StyleMenu {
        groups: [light_group, dark_group],
        radios: [light, dark],
        edit,
        popover,
    }
}

fn build_tabs(root: &gtk::Box) -> Tabs {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    bar.add_css_class("tabs");
    let nearby = gtk::ToggleButton::builder()
        .label("NEARBY")
        .active(true)
        .build();
    let tab = |text: &str| {
        gtk::ToggleButton::builder()
            .label(text)
            .group(&nearby)
            .build()
    };
    let tabs = Tabs {
        hidden: tab("HIDDEN"),
        saved: tab("SAVED"),
        hotspot: tab("HOTSPOT"),
        nearby: nearby.clone(),
    };
    // HIDDEN sits next to NEARBY: both are about what's in range.
    for tab in [&tabs.nearby, &tabs.hidden, &tabs.saved, &tabs.hotspot] {
        tab.add_css_class("tab");
        tab.set_focus_on_click(false);
        bar.append(tab);
    }
    root.append(&bar);
    tabs
}

fn build_telemetry(root: &gtk::Box) -> Telemetry {
    let tele = gtk::Box::new(gtk::Orientation::Vertical, 8);
    tele.add_css_class("tele");
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    top.add_css_class("tele-top");
    let ssid = label("", "ssid");
    ssid.set_hexpand(true);
    ssid.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let live = label("", "live");
    top.append(&ssid);
    top.append(&live);
    tele.append(&top);

    let grid = gtk::Grid::builder()
        .column_spacing(12)
        .row_spacing(8)
        .column_homogeneous(true)
        .build();
    let readouts = format::readouts(None, None).map(|(name, _, _)| {
        let cell = gtk::Box::new(gtk::Orientation::Vertical, 1);
        cell.append(&label(name, "readout-label"));
        let value = label("", "readout-value");
        value.set_ellipsize(gtk::pango::EllipsizeMode::End);
        cell.append(&value);
        (cell, value)
    });
    for ((cell, _), i) in readouts.iter().zip(0..) {
        grid.attach(cell, i % 3, i / 3, 1, 1);
    }
    tele.append(&grid);
    root.append(&tele);
    Telemetry {
        ssid,
        live,
        readouts: readouts.map(|(_, value)| value),
        grid,
        top,
    }
}

/// The filter entry, the tabs' pages, and the status line.
fn build_table(root: &gtk::Box) -> Table {
    let filter = gtk::SearchEntry::builder()
        .placeholder_text("Filter networks")
        .visible(false)
        .build();
    filter.add_css_class("filter");
    root.append(&filter);

    let nearby = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let (head, nearby_columns) =
        widgets::heading("SSID", ["SIGNAL", "dBm", "SEC", "APs"], TABLE_GAP);
    nearby.append(&head);
    let (nearby_list, nearby_empty) = widgets::list(gtk::SelectionMode::Single, NEARBY_EMPTY);
    nearby.append(&widgets::scrolled(&nearby_list));

    let (saved_page, saved_list, saved_empty, saved_columns) = saved::page();
    let hidden = hidden::Page::new();
    let hotspot = hotspot::Page::new();
    let stack = gtk::Stack::builder().vexpand(true).build();
    stack.add_named(&nearby, Some("nearby"));
    stack.add_named(&hidden.root, Some("hidden"));
    stack.add_named(&saved_page, Some("saved"));
    stack.add_named(&hotspot.root, Some("hotspot"));
    root.append(&stack);

    let status = label("", "status");
    status.set_wrap(true);
    status.set_visible(false);
    root.append(&status);

    Table {
        filter,
        stack,
        nearby_list,
        nearby_empty,
        nearby_columns,
        hidden,
        saved_list,
        saved_empty,
        saved_columns,
        hotspot,
        status,
    }
}

/// A button for each action.
fn build_actions(root: &gtk::Box) -> Actions {
    // Buttons have one fixed width (style.css) and sit on the left. Four of
    // them with 6 px gaps fit the 390 px window.
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bar.add_css_class("actions");
    let button = |what: &str| {
        let b = gtk::Button::builder()
            .label(what)
            .focus_on_click(false)
            .build();
        b.add_css_class("action");
        bar.append(&b);
        b
    };
    let actions = Actions {
        connect: button("Connect"),
        disconnect: button("Disconnect"),
        rescan: button("Rescan"),
        forget: button("Forget"),
        start: button("Start"),
        stop: button("Stop"),
        filter: button("Filter"),
    };
    root.append(&bar);
    actions
}
