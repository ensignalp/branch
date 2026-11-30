//! Shift'in bileşenleri (shift-rust/src/ui/widgets.rs ve explorer.rs `Menu`):
//! başlıksız kart mesaj diyaloğu, segmentli denetim ve ikonlu menü.

use crate::ui::icons;
use gtk4::prelude::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Danger,
    Error,
    Info,
}

/// Shift tarzı kalıcı ileti: ikon karosu, başlık, metin ve düğme satırı.
/// `buttons` = (etiket, css sınıfı); `on_choice` tıklanan sırayı alır.
/// Escape / pencereyi kapatmak `cancel` sayılır.
#[allow(clippy::too_many_arguments)]
pub fn message<F: Fn(usize) + 'static>(
    parent: Option<&gtk4::Window>,
    tone: Tone,
    title: &str,
    body: &str,
    buttons: &[(&str, &str)],
    default: usize,
    cancel: Option<usize>,
    on_choice: F,
) {
    let win = gtk4::Window::builder()
        .modal(true)
        .resizable(false)
        .default_width(420)
        .css_classes(["branch-dialog", "message-dialog"])
        .build();
    if let Some(p) = parent {
        win.set_transient_for(Some(p));
    }
    // Başlık çubuğu yok: kartın kendisi pencere.
    win.set_decorated(false);

    let body_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(14)
        .css_classes(["dialog-body", "message-body"])
        .build();
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    let (tile_css, icon) = match tone {
        Tone::Danger => ("danger", icons::DELETE),
        Tone::Error => ("error", icons::WARNING),
        Tone::Info => ("error", icons::INFO),
    };
    let tile = gtk4::Box::builder()
        .css_classes(["message-icon", tile_css])
        .valign(gtk4::Align::Start)
        .build();
    let img = gtk4::Image::from_icon_name(icon);
    img.set_hexpand(true);
    img.set_halign(gtk4::Align::Center);
    tile.append(&img);
    head.append(&tile);
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    text.set_hexpand(true);
    text.append(
        &gtk4::Label::builder()
            .label(title)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["message-title"])
            .build(),
    );
    text.append(
        &gtk4::Label::builder()
            .label(body)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk4::pango::WrapMode::WordChar)
            .selectable(tone == Tone::Error)
            .max_width_chars(52)
            .css_classes(["message-text"])
            .build(),
    );
    head.append(&text);
    body_box.append(&head);

    let row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk4::Align::End)
        .margin_top(4)
        .build();
    let on_choice = Rc::new(on_choice);
    let done = Rc::new(std::cell::Cell::new(false));
    let mut default_btn = None;
    for (i, (label, class)) in buttons.iter().enumerate() {
        let b = gtk4::Button::builder()
            .label(*label)
            .css_classes([*class])
            .build();
        let (w, cb, d) = (win.clone(), Rc::clone(&on_choice), Rc::clone(&done));
        b.connect_clicked(move |_| {
            d.set(true);
            w.close();
            cb(i);
        });
        if i == default {
            default_btn = Some(b.clone());
        }
        row.append(&b);
    }
    body_box.append(&row);
    win.set_child(Some(&body_box));
    if let Some(b) = &default_btn {
        win.set_default_widget(Some(b));
    }

    let keys = gtk4::EventControllerKey::new();
    let w = win.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk4::gdk::Key::Escape {
            w.close();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    win.add_controller(keys);
    let (cb, d) = (Rc::clone(&on_choice), Rc::clone(&done));
    win.connect_close_request(move |_| {
        if !d.get() {
            d.set(true);
            if let Some(c) = cancel {
                cb(c);
            }
        }
        glib::Propagation::Proceed
    });
    win.present();
    if let Some(b) = default_btn {
        b.grab_focus();
    }
}

/// Segmentli denetim (hap grubu): az seçenekte açılır listenin modern karşılığı.
pub fn segmented<F: Fn(usize) + 'static>(
    labels: &[&str],
    selected: usize,
    on_change: F,
) -> gtk4::Box {
    let bx = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .css_classes(["segmented"])
        .valign(gtk4::Align::Center)
        .homogeneous(true)
        .build();
    let on_change = Rc::new(on_change);
    let mut first: Option<gtk4::ToggleButton> = None;
    for (i, label) in labels.iter().enumerate() {
        let b = gtk4::ToggleButton::builder().label(*label).build();
        if let Some(f) = &first {
            b.set_group(Some(f));
        } else {
            first = Some(b.clone());
        }
        b.set_active(i == selected);
        let cb = Rc::clone(&on_change);
        b.connect_toggled(move |b| {
            if b.is_active() {
                cb(i);
            }
        });
        bx.append(&b);
    }
    bx
}

/// Shift'in açılır menüsü: ikonlar, kısayol rozetleri, isteğe bağlı başlık.
pub struct Menu {
    pub pop: gtk4::Popover,
    list: gtk4::Box,
}

impl Menu {
    pub fn new() -> Self {
        let list = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(1)
            .width_request(236)
            .build();
        let pop = gtk4::Popover::builder()
            .has_arrow(false)
            .css_classes(["branch-menu"])
            .child(&list)
            .build();
        Self { pop, list }
    }

    pub fn header(&self, icon: &str, title: &str, subtitle: &str) {
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(10)
            .css_classes(["menu-header"])
            .build();
        let tile = gtk4::Box::builder()
            .css_classes(["menu-header-icon"])
            .valign(gtk4::Align::Center)
            .hexpand(false)
            .build();
        let img = gtk4::Image::from_icon_name(icon);
        img.set_hexpand(true);
        img.set_halign(gtk4::Align::Center);
        tile.append(&img);
        row.append(&tile);
        let text = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        text.set_valign(gtk4::Align::Center);
        text.append(
            &gtk4::Label::builder()
                .label(title)
                .xalign(0.0)
                .max_width_chars(24)
                .ellipsize(gtk4::pango::EllipsizeMode::Middle)
                .css_classes(["heading"])
                .build(),
        );
        if !subtitle.is_empty() {
            text.append(
                &gtk4::Label::builder()
                    .label(subtitle)
                    .xalign(0.0)
                    .css_classes(["caption", "dim"])
                    .build(),
            );
        }
        row.append(&text);
        self.list.append(&row);
        self.separator();
    }

    pub fn item(
        &self,
        icon: &str,
        label: &str,
        accel: Option<&str>,
        destructive: bool,
        f: impl Fn() + 'static,
    ) {
        let b = gtk4::Button::builder().css_classes(["menu-item"]).build();
        if destructive {
            b.add_css_class("destructive");
        }
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let img = gtk4::Image::from_icon_name(icon);
        img.add_css_class("menu-icon");
        row.append(&img);
        row.append(
            &gtk4::Label::builder()
                .label(label)
                .xalign(0.0)
                .hexpand(true)
                .build(),
        );
        if let Some(a) = accel {
            row.append(
                &gtk4::Label::builder()
                    .label(a)
                    .css_classes(["menu-accel"])
                    .build(),
            );
        }
        b.set_child(Some(&row));
        let pop = self.pop.clone();
        b.connect_clicked(move |_| {
            pop.popdown();
            f();
        });
        self.list.append(&b);
    }

    pub fn separator(&self) {
        self.list
            .append(&gtk4::Separator::builder().css_classes(["menu-sep"]).build());
    }
}
