//! Pencere içi geçici bildirim (Shift `Toaster`): GTK'nın `.app-notification`
//! sınıfıyla, alt ortada kayarak gelir ve kendiliğinden kapanır.

use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
pub struct Toaster {
    pub overlay: gtk4::Overlay,
    revealer: gtk4::Revealer,
    label: gtk4::Label,
    hide_src: Rc<RefCell<Option<glib::SourceId>>>,
}

impl Toaster {
    pub fn new() -> Self {
        let overlay = gtk4::Overlay::new();
        let label = gtk4::Label::builder()
            .wrap(true)
            .max_width_chars(70)
            .build();
        let close = crate::ui::icons::icon_button(crate::ui::icons::CLOSE, "Kapat");
        let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        b.add_css_class("app-notification");
        b.append(&label);
        b.append(&close);
        let revealer = gtk4::Revealer::builder()
            .child(&b)
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::End)
            .margin_bottom(48)
            .transition_type(gtk4::RevealerTransitionType::SlideUp)
            .transition_duration(260)
            .build();
        overlay.add_overlay(&revealer);
        let r = revealer.clone();
        close.connect_clicked(move |_| r.set_reveal_child(false));
        Self {
            overlay,
            revealer,
            label,
            hide_src: Rc::new(RefCell::new(None)),
        }
    }

    pub fn show(&self, msg: &str) {
        self.label.set_text(msg);
        self.revealer.set_reveal_child(true);
        if let Some(id) = self.hide_src.borrow_mut().take() {
            id.remove();
        }
        let r = self.revealer.clone();
        let src = Rc::clone(&self.hide_src);
        let id = glib::timeout_add_local_once(std::time::Duration::from_secs(4), move || {
            r.set_reveal_child(false);
            src.borrow_mut().take();
        });
        *self.hide_src.borrow_mut() = Some(id);
    }
}
