//! Geliştirici kancası: `BRANCH_SNAPSHOT_DIR=/yol branch` her sekmeyi gerçek
//! UI yollarıyla sürer, PNG olarak kaydeder ve çıkar. Görsel doğrulama ve
//! belge ekran görüntüleri içindir; normal kullanımda devre dışıdır.

use crate::ui::app::AppEvent;
use crate::ui::window::AppWindow;
use gtk4::prelude::*;
use std::rc::Rc;

type Step = (&'static str, Box<dyn Fn(&AppWindow)>);

pub fn save_png(widget: &impl IsA<gtk4::Widget>, path: &str) {
    let w = widget.as_ref();
    let (width, height) = (w.width(), w.height());
    let paintable = gtk4::WidgetPaintable::new(Some(w));
    let snap = gtk4::Snapshot::new();
    paintable.snapshot(&snap, width as f64, height as f64);
    let (Some(node), Some(native)) = (snap.to_node(), w.native()) else {
        return;
    };
    let Some(renderer) = native.renderer() else {
        return;
    };
    let tex = renderer.render_texture(node, None);
    let _ = tex.save_to_png(path);
    let (min, nat, _, _) = w.measure(gtk4::Orientation::Horizontal, -1);
    eprintln!("devshot: {path} ({width}x{height}, min genişlik {min}, doğal {nat})");
}

/// Adımlar: (bekleme ms, eylem). Her eylem sonrası bir ekran görüntüsü.
pub fn run(win: Rc<AppWindow>, dir: String) {
    // Bağlı istemci yokken kare saati ilerlemez; animasyonlu geçiş bitmez.
    win.stack()
        .set_transition_type(gtk4::StackTransitionType::None);
    let steps: Vec<Step> = vec![
        (
            "01-degisiklikler",
            Box::new(|w| {
                goto(w, "changes");
                // İlk aşamalanmamış satırı seç (fare seçimiyle aynı sinyal yolu).
                if let Some(page) = w.stack().child_by_name("changes")
                    && let Some(lv) = find_listviews(&page).into_iter().next()
                    && let Some(m) = lv.model()
                {
                    m.select_item(0, true);
                }
            }),
        ),
        (
            "02-sanal-dallar",
            Box::new(|w| {
                if let Some(Ok(repo)) = w.ctx().repo() {
                    let mut st = branch_core::lanes::load(&repo);
                    if st.lanes.is_empty() {
                        let l = branch_core::lanes::add_lane(
                            &repo,
                            &mut st,
                            "belgeler",
                            Some("belgeler"),
                        )
                        .unwrap();
                        let _ = branch_core::lanes::add_rule(&repo, &mut st, "docs/**", &l.id);
                        let _ =
                            branch_core::lanes::add_lane(&repo, &mut st, "arayüz", Some("arayuz"));
                    }
                }
                w.ctx().emit(AppEvent::RefreshAll);
                goto(w, "lanes");
            }),
        ),
        (
            "03-gecmis",
            Box::new(|w| {
                goto(w, "history");
                if let Some(list) = find_lists(w.stack().visible_child().unwrap().upcast_ref())
                    .into_iter()
                    .next()
                    && let Some(row) = list.row_at_index(0)
                {
                    list.select_row(Some(&row));
                }
            }),
        ),
        ("04-dallar", Box::new(|w| goto(w, "branches"))),
        ("05-pull-requestler", Box::new(|w| goto(w, "pulls"))),
        ("06-issues", Box::new(|w| goto(w, "issues"))),
        (
            "07-birlestirme",
            Box::new(|w| {
                goto(w, "changes");
                // Depo birleştirme durumundaysa çözüm aracını aç (son adımda kaydedilir).
                if let Some(Ok(r)) = w.ctx().repo()
                    && r.state() == git2::RepositoryState::Merge
                {
                    crate::ui::dialogs::conflict_resolver(w.ctx());
                }
            }),
        ),
    ];
    // BRANCH_START_PAGE verilmişse yalnız o sayfanın adımı çalışır (sanal dal
    // kurulumu her zaman yapılır); sayfa ilk kareden önce seçili olduğu için
    // stil geçişi olmadan temiz görüntü alınır.
    let only = std::env::var("BRANCH_START_PAGE").ok();
    let page_of = |n: &str| match &n[3..] {
        "degisiklikler" | "birlestirme" => "changes",
        "sanal-dallar" => "lanes",
        "gecmis" => "history",
        "dallar" => "branches",
        "pull-requestler" => "pulls",
        _ => "issues",
    };
    let steps: Vec<Step> = match &only {
        Some(p) => steps
            .into_iter()
            .filter(|(n, _)| page_of(n) == p.as_str() || *n == "02-sanal-dallar")
            .collect(),
        None => steps,
    };
    // BRANCH_SHOT_EXTRA=rail → yan paneli daralt; prefs → Tercihler'i aç.
    match std::env::var("BRANCH_SHOT_EXTRA").as_deref() {
        Ok("rail") => {
            let w0 = win.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                let _ = gtk4::prelude::WidgetExt::activate_action(
                    &w0.widget,
                    "win.toggle-sidebar",
                    None,
                );
            });
        }
        Ok("prefs") => crate::ui::prefs::open(win.ctx()),
        Ok("menu") => {
            let w = win.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                if let Some(tb) = w.widget.titlebar()
                    && let Some(mb) = find_menubutton(&tb)
                {
                    mb.popup();
                }
            });
        }
        Ok("confirm") => {
            let w = win.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                crate::ui::dialogs::confirm_destructive(
                    Some(&w.widget),
                    "Dalı sil",
                    "“ozellik” yerel dalı silinecek. İşlem geçmişinden geri alınabilir.",
                    "Dalı sil",
                    || {},
                );
            });
        }
        _ => {}
    }
    let steps = Rc::new(steps);
    fn next(win: Rc<AppWindow>, dir: String, steps: Rc<Vec<Step>>, i: usize) {
        if i >= steps.len() {
            // Açık açılır menüler (popover) de kaydedilir.
            for (k, p) in find_popovers(win.widget.upcast_ref()).iter().enumerate() {
                if let Some(c) = p.child() {
                    save_png(&c, &format!("{dir}/98-menu-{k}.png"));
                }
            }
            // Son olarak açık diyalogları (varsa) kaydet ve çık.
            for (n, t) in gtk4::Window::list_toplevels().iter().enumerate() {
                if let Some(d) = t.downcast_ref::<gtk4::Window>()
                    && d != win.widget.upcast_ref::<gtk4::Window>()
                    && d.is_visible()
                {
                    save_png(d, &format!("{dir}/99-diyalog-{n}.png"));
                }
            }
            win.widget.application().unwrap().quit();
            return;
        }
        (steps[i].1)(&win);
        glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            save_png(&win.widget, &format!("{dir}/{}.png", steps[i].0));
            next(win, dir, steps, i + 1);
        });
    }
    glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
        next(win, dir, steps, 0)
    });
}

fn find_lists(w: &gtk4::Widget) -> Vec<gtk4::ListBox> {
    let mut out = Vec::new();
    if let Some(l) = w.downcast_ref::<gtk4::ListBox>()
        && !l.has_css_class("navigation-sidebar")
    {
        out.push(l.clone());
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        if ch.is_visible() {
            out.extend(find_lists(&ch));
        }
        c = ch.next_sibling();
    }
    out
}

/// Tam sırada sayfaya geç; tek sayfa kipinde sayfa zaten başlangıçta seçili.
fn goto(w: &AppWindow, page: &str) {
    if std::env::var("BRANCH_START_PAGE").is_err() {
        w.stack().set_visible_child_name(page);
    }
}

fn find_listviews(w: &gtk4::Widget) -> Vec<gtk4::ListView> {
    let mut out = Vec::new();
    if let Some(l) = w.downcast_ref::<gtk4::ListView>() {
        out.push(l.clone());
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        out.extend(find_listviews(&ch));
        c = ch.next_sibling();
    }
    out
}

fn find_menubutton(w: &gtk4::Widget) -> Option<gtk4::MenuButton> {
    if let Some(m) = w.downcast_ref::<gtk4::MenuButton>() {
        return Some(m.clone());
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        if let Some(m) = find_menubutton(&ch) {
            return Some(m);
        }
        c = ch.next_sibling();
    }
    None
}

fn find_popovers(w: &gtk4::Widget) -> Vec<gtk4::Popover> {
    let mut out = Vec::new();
    if let Some(p) = w.downcast_ref::<gtk4::Popover>()
        && p.is_visible()
    {
        out.push(p.clone());
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        out.extend(find_popovers(&ch));
        c = ch.next_sibling();
    }
    out
}
