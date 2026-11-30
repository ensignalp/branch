//! Klasör seçimi: XDG masaüstü portalı (org.freedesktop.portal.FileChooser).
//!
//! GNOME'da portalı xdg-desktop-portal-gnome sağlar ve GNOME 47+ ile seçici
//! Nautilus'tur; KDE'de Dolphin tabanlı seçici gelir. Wayland'de pencere
//! tanıtıcısı xdg-foreign ile dışa aktarılır, böylece seçici Branch
//! penceresine bağlı (modal) açılır. Portal yoksa GTK'nın kendi seçicisi
//! (`GtkFileDialog`) kullanılır.

use gtk4::gio;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Tek seferlik "seçildi" geri çağırması (paylaşılan, alınınca boşalır).
type OnPick = Rc<RefCell<Option<Box<dyn FnOnce(String)>>>>;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";

thread_local! {
    static COUNTER: Cell<u32> = const { Cell::new(0) };
}

/// Klasör seçtirir; seçilirse `on_ok(yol)` çağrılır.
pub fn choose_folder(
    parent: Option<&gtk4::Window>,
    title: &str,
    start: Option<&str>,
    on_ok: impl FnOnce(String) + 'static,
) {
    let on_ok: OnPick = Rc::new(RefCell::new(Some(Box::new(on_ok))));
    let title = title.to_string();
    let start = start.map(|s| s.to_string());
    let parent = parent.cloned();
    let anchor = parent.clone();
    with_parent_handle(anchor.as_ref(), move |handle, unexport| {
        let fallback = {
            let on_ok = on_ok.clone();
            let parent = parent.clone();
            let title = title.clone();
            let start = start.clone();
            move || gtk_fallback(parent.as_ref(), &title, start.as_deref(), on_ok)
        };
        if let Err(e) = portal_open(&handle, &title, start.as_deref(), on_ok.clone(), unexport) {
            eprintln!("portal kullanılamadı ({e}), GTK seçicisine geçiliyor");
            fallback();
        }
    });
}

/// Wayland'de xdg-foreign tanıtıcısı ("wayland:…"), aksi hâlde boş dize.
fn with_parent_handle(
    parent: Option<&gtk4::Window>,
    f: impl FnOnce(String, Box<dyn FnOnce()>) + 'static,
) {
    let toplevel = parent
        .and_then(|w| w.surface())
        .and_then(|s| s.downcast::<gdk4_wayland::WaylandToplevel>().ok());
    let Some(tl) = toplevel else {
        f(String::new(), Box::new(|| {}));
        return;
    };
    let f = RefCell::new(Some(f));
    let ok = tl.export_handle(move |tl, res| {
        let Some(f) = f.borrow_mut().take() else {
            return;
        };
        match res {
            Ok(h) => {
                let tl = tl.clone();
                let h2 = h.to_string();
                f(
                    format!("wayland:{h}"),
                    Box::new(move || tl.drop_exported_handle(&h2)),
                );
            }
            Err(_) => f(String::new(), Box::new(|| {})),
        }
    });
    let _ = ok;
}

fn portal_open(
    parent_handle: &str,
    title: &str,
    start: Option<&str>,
    on_ok: OnPick,
    unexport: Box<dyn FnOnce()>,
) -> Result<(), glib::Error> {
    let conn = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let sender = conn
        .unique_name()
        .map(|n| n.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    let n = COUNTER.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    let token = format!("branch{}_{n}", std::process::id());
    let request_path = format!("{PATH}/request/{sender}/{token}");

    // Yanıt sinyaline çağrıdan ÖNCE abone ol (yarış koşulunu önler).
    let sub_id: Rc<RefCell<Option<gio::SignalSubscriptionId>>> = Rc::new(RefCell::new(None));
    let unexport = RefCell::new(Some(unexport));
    let (conn2, sub2) = (conn.clone(), sub_id.clone());
    #[allow(deprecated)]
    let id = conn.signal_subscribe(
        Some(PORTAL),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        Some(&request_path),
        None,
        gio::DBusSignalFlags::NO_MATCH_RULE,
        move |_, _, _, _, _, params| {
            if let Some(id) = sub2.borrow_mut().take() {
                #[allow(deprecated)]
                conn2.signal_unsubscribe(id);
            }
            if let Some(u) = unexport.borrow_mut().take() {
                u();
            }
            let code = params.child_value(0).get::<u32>().unwrap_or(2);
            if code != 0 {
                return; // vazgeçildi
            }
            let results = params.child_value(1);
            let uri = glib::VariantDict::new(Some(&results))
                .lookup_value("uris", Some(glib::VariantTy::STRING_ARRAY))
                .and_then(|v| v.get::<Vec<String>>())
                .and_then(|v| v.into_iter().next());
            if let Some(path) = uri.and_then(|u| gio::File::for_uri(&u).path())
                && let Some(cb) = on_ok.borrow_mut().take()
            {
                cb(path.to_string_lossy().into_owned());
            }
        },
    );
    *sub_id.borrow_mut() = Some(id);

    let options = glib::VariantDict::new(None);
    options.insert_value("handle_token", &token.to_variant());
    options.insert_value("directory", &true.to_variant());
    options.insert_value("modal", &true.to_variant());
    options.insert_value("accept_label", &"Seç".to_variant());
    if let Some(dir) = start.filter(|d| std::path::Path::new(d).is_dir()) {
        let mut bytes = dir.as_bytes().to_vec();
        bytes.push(0);
        options.insert_value("current_folder", &bytes.to_variant());
    }
    let args = (parent_handle, title, options.end()).to_variant();
    let reply = conn.call_sync(
        Some(PORTAL),
        PATH,
        "org.freedesktop.portal.FileChooser",
        "OpenFile",
        Some(&args),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
    );
    if let Err(e) = reply {
        if let Some(id) = sub_id.borrow_mut().take() {
            #[allow(deprecated)]
            conn.signal_unsubscribe(id);
        }
        return Err(e);
    }
    Ok(())
}

fn gtk_fallback(parent: Option<&gtk4::Window>, title: &str, start: Option<&str>, on_ok: OnPick) {
    let dlg = gtk4::FileDialog::builder()
        .title(title)
        .modal(true)
        .accept_label("Seç")
        .build();
    if let Some(d) = start {
        dlg.set_initial_folder(Some(&gio::File::for_path(d)));
    }
    dlg.select_folder(parent, gio::Cancellable::NONE, move |res| {
        if let Ok(f) = res
            && let Some(p) = f.path()
            && let Some(cb) = on_ok.borrow_mut().take()
        {
            cb(p.to_string_lossy().into_owned());
        }
    });
}
