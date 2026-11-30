//! GTK4 arayüz modülleri.
//!
//! `GtkDialog` GTK 4.10 itibarıyla deprecated ama tüm GTK 4.x serisinde
//! destekleniyor; libadwaita bağımlılığı eklememek için bilinçli tercih.
#![allow(deprecated)]

pub mod accent;
pub mod app;
pub mod branches;
pub mod changes;
pub mod devshot;
pub mod dialogs;
pub mod diff_view;
pub mod filetree;
pub mod github;
pub mod history;
pub mod icons;
pub mod lanes;
pub mod portal;
pub mod prefs;
pub mod theme;
pub mod toast;
pub mod widgets;
pub mod window;
