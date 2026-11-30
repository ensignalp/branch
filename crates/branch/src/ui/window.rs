//! Ana pencere — Shift yerleşimi: sol gezinme çubuğu (marka, depo seçici,
//! sayaçlı sayfalar, senkron durum kartı, hesap, tercihler), sağda büyük
//! sayfa başlığı + senkron eylemleri, altta toast bildirimleri.
//!
//! Kararlılık ve performans:
//! - Yenilemeler birleştirilir: aynı tür iş sürerken gelen istek kuyruğa tek
//!   bir "bekleyen" bayrağı olarak girer (art arda onlarca tarama yapılmaz).
//! - Dosya izleyici olayları 450 ms geciktirilir; .git değişikliği tam
//!   yenileme, çalışma dizini değişikliği yalnız durum yenilemesi tetikler.
//! - Pencere odağa gelince (tercihe bağlı) durum tazelenir; otomatik getirme
//!   zamanlayıcısı arka planda sessizce çalışır.
//! - Uzun ağ işlemlerinde ilerleme ve İptal düğmesi gösterilir.
//!
//! Yan panel sürüklenerek genişletilir; F9 ya da başlık düğmesiyle ikon
//! rayına (≈64 px) daraltılır, dar pencerede kendiliğinden daralır.

use crate::ui::app::{AppEvent, SharedCtx, UiError};
use crate::ui::branches::BranchesView;
use crate::ui::changes::ChangesView;
use crate::ui::github::{IssuesView, PullsView};
use crate::ui::history::HistoryView;
use crate::ui::icons;
use crate::ui::lanes::LanesView;
use crate::ui::toast::Toaster;
use crate::ui::{dialogs, github};
use branch_core::ErrorKind;
use branch_core::watch::{Change, WatchMode};
use gtk4::prelude::*;
use gtk4::{
    ApplicationWindow, Box as GtkBox, Button, Label, ListBox, Orientation, Spinner, Stack,
    ToggleButton,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// (sayfa adı, başlık, ikon)
const PAGES: [(&str, &str, &str); 6] = [
    ("changes", "Değişiklikler", icons::CHANGES),
    ("lanes", "Sanal Dallar", icons::LANES),
    ("history", "Geçmiş", icons::HISTORY),
    ("branches", "Dallar", icons::BRANCH),
    ("pulls", "Pull Request'ler", icons::PULL_REQUEST),
    ("issues", "Issues", icons::ISSUE),
];

/// Shift: yüzen kartlar arası boşluk.
const GAP: i32 = 3;
const SIDEBAR_WIDTH: i32 = 232;

struct NavItem {
    button: ToggleButton,
    count: Label,
}

/// Birleştirilen arka plan işi: sürerken gelen istekler tek bayrağa iner.
#[derive(Default)]
struct Coalesce {
    running: Cell<bool>,
    pending: Cell<bool>,
}

impl Coalesce {
    /// true: şimdi başlat. false: sürüyor, bekleyen olarak işaretlendi.
    fn begin(&self) -> bool {
        if self.running.get() {
            self.pending.set(true);
            false
        } else {
            self.running.set(true);
            true
        }
    }
    /// İş bitti; bekleyen varsa true (yeniden başlatılmalı).
    fn end(&self) -> bool {
        self.running.set(false);
        self.pending.replace(false)
    }
}

pub struct AppWindow {
    pub widget: ApplicationWindow,
    ctx: SharedCtx,
    changes: ChangesView,
    lanes: LanesView,
    history: HistoryView,
    branches: BranchesView,
    issues: IssuesView,
    pulls: PullsView,
    stack: Stack,
    nav: Vec<NavItem>,
    toaster: Toaster,
    page_title: Label,
    page_chip: Label,
    sidebar_rev: gtk4::Revealer,
    repo_list: ListBox,
    repo_paths: Rc<RefCell<Vec<String>>>,
    repo_name: Label,
    repo_sub: Label,
    repo_tile: gtk4::Image,
    sync_dot: GtkBox,
    sync_title: Label,
    sync_line: Label,
    progress: gtk4::ProgressBar,
    progress_row: GtkBox,
    publish_btn: Button,
    push_btn: Button,
    account_label: Label,
    status_job: Coalesce,
    branches_job: Coalesce,
    watcher: RefCell<Option<branch_core::watch::RepoWatcher>>,
    watched_path: RefCell<Option<String>>,
    watch_mode: Cell<Option<WatchMode>>,
    watch_debounce: Rc<RefCell<Option<glib::SourceId>>>,
    watch_full: Cell<bool>,
    auto_fetch: RefCell<Option<glib::SourceId>>,
    last_refresh: Cell<Option<Instant>>,
    last_behind: Cell<usize>,
}

impl AppWindow {
    pub fn build(app: &gtk4::Application) -> Rc<AppWindow> {
        let (tx, rx) = async_channel::unbounded::<AppEvent>();
        let cfg = branch_core::config::AppConfig::load();
        let ctx = Rc::new(crate::ui::app::Ctx::new(tx, cfg));
        let prefs = ctx.prefs();

        let changes = ChangesView::new(&ctx);
        let lanes = LanesView::new(&ctx);
        let history = HistoryView::new(&ctx);
        let branches = BranchesView::new(&ctx);
        let issues = IssuesView::new(&ctx);
        let pulls = PullsView::new(&ctx);

        // ---------------------------------------------------------- sayfalar
        let stack = Stack::builder()
            .vexpand(true)
            .hexpand(true)
            .transition_type(gtk4::StackTransitionType::Crossfade)
            .transition_duration(220)
            .build();
        stack.add_named(changes.widget(), Some("changes"));
        stack.add_named(lanes.widget(), Some("lanes"));
        stack.add_named(history.widget(), Some("history"));
        stack.add_named(branches.widget(), Some("branches"));
        stack.add_named(pulls.widget(), Some("pulls"));
        stack.add_named(issues.widget(), Some("issues"));

        // Sayfa başlığı + senkron eylemleri.
        let page_title = Label::builder()
            .label("Değişiklikler")
            .css_classes(["page-title"])
            .build();
        let page_chip = Label::builder()
            .css_classes(["chip"])
            .valign(gtk4::Align::Center)
            .visible(false)
            .build();
        let spinner = Spinner::builder().spinning(true).visible(false).build();
        let undo_btn = icons::icon_button(icons::UNDO, "İşlem geçmişi ve geri alma (Ctrl+Z)");
        let publish_btn = icons::button(icons::PUBLISH, "Yayınla");
        publish_btn.add_css_class("publish");
        publish_btn.set_tooltip_text(Some("Bu depoyu GitHub'da yayınla"));
        publish_btn.set_visible(false);
        let fetch_btn = icons::button(icons::FETCH, "Getir");
        fetch_btn.set_tooltip_text(Some("Uzaktaki değişiklikleri indir (fetch)"));
        let pull_btn = icons::button(icons::PULL, "Çek");
        pull_btn.set_tooltip_text(Some("İndir ve birleştir (pull) — Ctrl+Shift+P"));
        let push_btn = icons::button(icons::PUSH, "İt");
        push_btn.set_tooltip_text(Some("Commit'leri uzağa gönder (push) — Ctrl+P"));
        push_btn.add_css_class("suggested-action");
        let sync = GtkBox::new(Orientation::Horizontal, 0);
        sync.add_css_class("linked");
        sync.append(&fetch_btn);
        sync.append(&pull_btn);
        let head = GtkBox::new(Orientation::Horizontal, 10);
        head.set_margin_bottom(14);
        head.append(&page_title);
        head.append(&page_chip);
        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        head.append(&spacer);
        head.append(&spinner);
        head.append(&undo_btn);
        head.append(&publish_btn);
        head.append(&sync);
        head.append(&push_btn);

        let content = GtkBox::new(Orientation::Vertical, 0);
        // Shift sayfa boşlukları.
        content.set_margin_top(24);
        content.set_margin_bottom(16);
        content.set_margin_start(28);
        content.set_margin_end(28);
        content.append(&head);
        content.append(&stack);

        // ------------------------------------------------------- kenar çubuğu
        let sidebar = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .css_classes(["sidebar"])
            .build();
        let brand = GtkBox::new(Orientation::Horizontal, 10);
        brand.set_margin_start(6);
        brand.set_margin_top(2);
        brand.set_margin_bottom(12);
        let logo = gtk4::Image::from_icon_name(branch_core::config::APP_ID);
        logo.set_pixel_size(30);
        brand.append(&logo);
        let brand_label = Label::builder()
            .label("Branch")
            .css_classes(["brand"])
            .build();
        brand.append(&brand_label);
        sidebar.append(&brand);

        // Depo seçici kartı + açılır liste.
        let repo_tile = gtk4::Image::from_icon_name(icons::REPO);
        repo_tile.add_css_class("repo-tile");
        repo_tile.set_valign(gtk4::Align::Center);
        let repo_name = Label::builder()
            .label("Depo seçilmedi")
            .xalign(0.0)
            .css_classes(["heading"])
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        let repo_sub = Label::builder()
            .label("eklemek için tıklayın")
            .xalign(0.0)
            .css_classes(["dim", "caption"])
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        let names = GtkBox::new(Orientation::Vertical, 0);
        names.set_hexpand(true);
        names.set_valign(gtk4::Align::Center);
        names.append(&repo_name);
        names.append(&repo_sub);
        let caret = gtk4::Image::from_icon_name(icons::CARET);
        let switch_row = GtkBox::new(Orientation::Horizontal, 10);
        switch_row.append(&repo_tile);
        switch_row.append(&names);
        switch_row.append(&caret);

        let repo_list = ListBox::new();
        repo_list.add_css_class("repo-list");
        let pop_box = GtkBox::new(Orientation::Vertical, 4);
        pop_box.set_width_request(300);
        pop_box.append(
            &Label::builder()
                .label("DEPOLAR")
                .xalign(0.0)
                .margin_start(6)
                .css_classes(["section-title"])
                .build(),
        );
        pop_box.append(
            &gtk4::ScrolledWindow::builder()
                .child(&repo_list)
                .max_content_height(360)
                .propagate_natural_height(true)
                .hscrollbar_policy(gtk4::PolicyType::Never)
                .build(),
        );
        pop_box.append(&gtk4::Separator::new(Orientation::Horizontal));
        let menu_btn = |icon: &str, label: &str| {
            let b = icons::button(icon, label);
            b.add_css_class("flat");
            if let Some(c) = b.child() {
                c.set_halign(gtk4::Align::Start);
            }
            pop_box.append(&b);
            b
        };
        let open_btn = menu_btn(icons::FOLDER, "Var olan depoyu ekle…");
        let init_btn = menu_btn(icons::FOLDER_NEW, "Yeni yerel depo oluştur…");
        let clone_btn = menu_btn(icons::CLONE, "Klonla (URL / GitHub)…");
        let remove_btn = menu_btn(icons::REMOVE, "Seçili depoyu listeden çıkar");
        let popover = gtk4::Popover::builder()
            .child(&pop_box)
            .has_arrow(false)
            .build();
        let repo_switch = gtk4::MenuButton::builder()
            .child(&switch_row)
            .popover(&popover)
            .css_classes(["repo-switch"])
            .margin_bottom(12)
            .tooltip_text("Depo değiştir / ekle")
            .build();
        sidebar.append(&repo_switch);

        // Gezinme.
        let mut nav: Vec<NavItem> = Vec::new();
        for (i, (name, title, icon)) in PAGES.iter().enumerate() {
            let button = ToggleButton::builder().css_classes(["nav-item"]).build();
            let row = GtkBox::new(Orientation::Horizontal, 12);
            row.append(&gtk4::Image::from_icon_name(icon));
            let label = Label::builder()
                .label(*title)
                .xalign(0.0)
                .hexpand(true)
                .build();
            row.append(&label);
            let count = Label::builder()
                .css_classes(["nav-count"])
                .visible(false)
                .build();
            row.append(&count);
            button.set_child(Some(&row));
            button.set_tooltip_text(Some(&format!("{title} (Alt+{})", i + 1)));
            if let Some(first) = nav.first() {
                button.set_group(Some(&first.button));
            }
            let (stack, name, title_lbl, t) = (
                stack.clone(),
                name.to_string(),
                page_title.clone(),
                title.to_string(),
            );
            button.connect_toggled(move |b| {
                if b.is_active() {
                    stack.set_visible_child_name(&name);
                    title_lbl.set_text(&t);
                }
            });
            sidebar.append(&button);
            nav.push(NavItem { button, count });
        }
        nav[0].button.set_active(true);

        let sb_spacer = GtkBox::new(Orientation::Vertical, 0);
        sb_spacer.set_vexpand(true);
        sidebar.append(&sb_spacer);

        // Senkron durum kartı + ağ ilerlemesi.
        let sync_card = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .css_classes(["card", "padded"])
            .margin_bottom(8)
            .build();
        let sync_row = GtkBox::new(Orientation::Horizontal, 8);
        let sync_dot = GtkBox::builder()
            .css_classes(["status-dot"])
            .valign(gtk4::Align::Center)
            .build();
        let sync_title = Label::builder()
            .label("Depo yok")
            .xalign(0.0)
            .css_classes(["heading"])
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        sync_row.append(&sync_dot);
        sync_row.append(&sync_title);
        let sync_line = Label::builder()
            .label("Hazır.")
            .xalign(0.0)
            .max_width_chars(22)
            .wrap(true)
            .lines(2)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .css_classes(["dim", "caption"])
            .build();
        let progress = gtk4::ProgressBar::builder()
            .hexpand(true)
            .valign(gtk4::Align::Center)
            .css_classes(["sync-progress"])
            .build();
        let cancel_btn = icons::icon_button(icons::STOP, "İşlemi iptal et");
        let progress_row = GtkBox::new(Orientation::Horizontal, 6);
        progress_row.append(&progress);
        progress_row.append(&cancel_btn);
        progress_row.set_visible(false);
        sync_card.append(&sync_row);
        sync_card.append(&sync_line);
        sync_card.append(&progress_row);
        sidebar.append(&sync_card);

        let account_btn = Button::builder()
            .css_classes(["nav-item"])
            .tooltip_text("GitHub hesabı")
            .build();
        let arow = GtkBox::new(Orientation::Horizontal, 12);
        arow.append(&gtk4::Image::from_icon_name(icons::GITHUB));
        let account_label = Label::builder()
            .label("GitHub'a giriş yap")
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        arow.append(&account_label);
        account_btn.set_child(Some(&arow));
        sidebar.append(&account_btn);

        let settings_btn = Button::builder()
            .css_classes(["nav-item"])
            .tooltip_text("Ayarlar (Ctrl+,)")
            .build();
        let srow = GtkBox::new(Orientation::Horizontal, 12);
        srow.append(&gtk4::Image::from_icon_name(icons::SLIDERS));
        let slabel = Label::builder()
            .label("Ayarlar")
            .xalign(0.0)
            .hexpand(true)
            .build();
        srow.append(&slabel);
        srow.append(
            &Label::builder()
                .label("Ctrl+,")
                .css_classes(["kbd"])
                .build(),
        );
        settings_btn.set_child(Some(&srow));
        sidebar.append(&settings_btn);

        // ---------------------------------------------------------- yerleşim
        // Shift: kenar çubuğu yüzen bir kart; Revealer ile sağa kayarak
        // açılır/kapanır (240 ms), içerik pencere köşesiyle kırpılır.
        sidebar.set_width_request(SIDEBAR_WIDTH);
        // Açık hexpand=false şart: içerideki genişleyen etiketler bayrağı
        // yukarı taşır, kutu boş alanı kenar çubuğuyla paylaşır ve gizliyken
        // bile yer tutar (Shift'te de böyle ayarlı).
        sidebar.set_hexpand(false);
        sidebar.set_margin_top(GAP);
        sidebar.set_margin_bottom(GAP);
        sidebar.set_margin_start(GAP);
        let sidebar_rev = gtk4::Revealer::builder()
            .child(&sidebar)
            .transition_type(gtk4::RevealerTransitionType::SlideRight)
            .transition_duration(240)
            .reveal_child(!prefs.sidebar_collapsed)
            .hexpand(false)
            .build();
        let root = GtkBox::new(Orientation::Horizontal, 0);
        root.append(&sidebar_rev);
        root.append(&content);
        let toaster = Toaster::new();
        toaster.overlay.set_child(Some(&root));
        toaster.overlay.add_css_class("window-content");
        toaster.overlay.set_overflow(gtk4::Overflow::Hidden);

        let sidebar_btn = ToggleButton::builder()
            .icon_name(icons::SIDEBAR)
            .tooltip_text("Kenar çubuğu (Ctrl+B)")
            .css_classes(["flat", "sidebar-toggle"])
            .active(!prefs.sidebar_collapsed)
            .build();
        // Shift menüsü: ikonlar ve kısayol rozetleri.
        let menu = crate::ui::widgets::Menu::new();
        menu.header(
            branch_core::config::APP_ID,
            "Branch",
            concat!("Sürüm ", env!("CARGO_PKG_VERSION")),
        );
        {
            let w = ctx.clone();
            menu.item(
                icons::SLIDERS,
                "Ayarlar",
                Some("Ctrl+,"),
                false,
                move || crate::ui::prefs::open(&w),
            );
            let w = ctx.clone();
            menu.item(
                icons::UNDO,
                "İşlem geçmişi",
                Some("Ctrl+Z"),
                false,
                move || dialogs::undo_dialog(&w),
            );
            let w = ctx.clone();
            menu.item(icons::FETCH, "Yenile", Some("F5"), false, move || {
                w.emit(AppEvent::RefreshAll)
            });
            menu.separator();
            let w = ctx.clone();
            menu.item(
                icons::CLONE,
                "Depo klonla…",
                Some("Ctrl+O"),
                false,
                move || github::clone_dialog(&w),
            );
            menu.separator();
            let w = ctx.clone();
            menu.item(
                icons::HELP,
                "Klavye kısayolları",
                Some("Ctrl+?"),
                false,
                move || {
                    if let Some(p) = w.parent() {
                        let _ = p.activate_action("win.shortcuts", None);
                    }
                },
            );
            let w = ctx.clone();
            menu.item(icons::INFO, "Branch hakkında", None, false, move || {
                if let Some(p) = w.parent() {
                    let _ = p.activate_action("win.about", None);
                }
            });
        }
        let menu_button = gtk4::MenuButton::builder()
            .icon_name(icons::MENU)
            .popover(&menu.pop)
            .tooltip_text("Ana menü")
            .build();
        menu_button.add_css_class("flat");
        let csd = use_client_side_decorations(&prefs.titlebar);
        let header = gtk4::HeaderBar::new();
        if csd {
            header.set_title_widget(Some(
                &Label::builder()
                    .label("Branch")
                    .css_classes(["heading"])
                    .build(),
            ));
            header.pack_start(&sidebar_btn);
            header.pack_end(&menu_button);
        } else {
            // Başlığı masaüstü çiziyor: düğmeler sayfa başlığının iki ucunda.
            sidebar_btn.set_valign(gtk4::Align::Center);
            head.prepend(&sidebar_btn);
            head.append(&menu_button);
        }

        let widget = ApplicationWindow::builder()
            .application(app)
            .title("Branch")
            .icon_name(branch_core::config::APP_ID)
            .default_width(prefs.window_width.max(800))
            .default_height(prefs.window_height.max(560))
            .child(&toaster.overlay)
            .css_classes(["branch"])
            .build();
        if csd {
            widget.set_titlebar(Some(&header));
        }
        if prefs.window_maximized {
            widget.maximize();
        }
        *ctx.spinner.borrow_mut() = Some(spinner);
        *ctx.window.borrow_mut() = Some(widget.clone().upcast());

        let win = Rc::new(AppWindow {
            widget,
            ctx: ctx.clone(),
            changes,
            lanes,
            history,
            branches,
            issues,
            pulls,
            stack,
            nav,
            toaster,
            page_title,
            page_chip,
            sidebar_rev,
            repo_list,
            repo_paths: Rc::new(RefCell::new(Vec::new())),
            repo_name,
            repo_sub,
            repo_tile,
            sync_dot,
            sync_title,
            sync_line,
            progress,
            progress_row,
            publish_btn,
            push_btn,
            account_label,
            status_job: Coalesce::default(),
            branches_job: Coalesce::default(),
            watcher: RefCell::new(None),
            watched_path: RefCell::new(None),
            watch_mode: Cell::new(None),
            watch_debounce: Rc::new(RefCell::new(None)),
            watch_full: Cell::new(false),
            auto_fetch: RefCell::new(None),
            last_refresh: Cell::new(None),
            last_behind: Cell::new(0),
        });
        win.wire_repos(open_btn, init_btn, clone_btn, remove_btn, popover);
        win.wire_actions(
            undo_btn,
            fetch_btn,
            pull_btn,
            account_btn,
            settings_btn,
            cancel_btn,
        );
        win.wire_sidebar(&sidebar_btn);
        win.wire_shortcuts(app, &sidebar_btn);

        // Yığın değişince gezinme düğmesini eşitle ve tembel yükle.
        let w = win.clone();
        win.stack.connect_visible_child_name_notify(move |s| {
            let name = s
                .visible_child_name()
                .map(|n| n.to_string())
                .unwrap_or_default();
            if let Some(i) = PAGES.iter().position(|(n, _, _)| *n == name) {
                if !w.nav[i].button.is_active() {
                    w.nav[i].button.set_active(true);
                }
                w.page_title.set_text(PAGES[i].1);
            }
            w.update_chip();
            match name.as_str() {
                "issues" => w.issues.ensure_loaded(),
                "pulls" => w.pulls.ensure_loaded(),
                _ => {}
            }
        });

        // Odağa gelince durumu tazele (en fazla 3 sn'de bir).
        let w = win.clone();
        win.widget.connect_is_active_notify(move |win_| {
            if !win_.is_active() || !w.ctx.prefs().refresh_on_focus {
                return;
            }
            let stale = w
                .last_refresh
                .get()
                .map(|t| t.elapsed() > Duration::from_secs(3))
                .unwrap_or(true);
            if stale && w.ctx.repo_path.borrow().is_some() {
                // İzleyici yalnız .git'i izliyorsa çalışma dizini değişiklikleri buradan yakalanır.
                w.refresh_status();
            }
        });
        // Kapanırken yan panel genişliğini kaydet.
        let w = win.clone();
        win.widget.connect_close_request(move |_| {
            w.save_sidebar();
            glib::Propagation::Proceed
        });

        let win2 = win.clone();
        glib::spawn_future_local(async move {
            while let Ok(ev) = rx.recv().await {
                win2.handle_event(ev);
            }
        });

        win.update_account();
        win.restart_auto_fetch();
        // Açılışta son depo (tercihe bağlı).
        if prefs.open_last_repo
            && let Some(last) = prefs.last_repo.clone()
            && win.ctx.cfg.borrow().repos.iter().any(|r| r.path == last)
        {
            *win.ctx.repo_path.borrow_mut() = Some(last);
        }
        win.rebuild_repos();
        win.refresh_all();
        if let Ok(page) = std::env::var("BRANCH_START_PAGE") {
            win.stack.set_visible_child_name(&page);
        }
        win.widget.present();
        win.check_crash_log();
        if let Ok(dir) = std::env::var("BRANCH_SNAPSHOT_DIR") {
            crate::ui::devshot::run(win.clone(), dir);
        }
        win
    }

    // Geliştirici ekran görüntüsü kancası için erişimciler.
    pub fn stack(&self) -> &Stack {
        &self.stack
    }
    pub fn ctx(&self) -> &SharedCtx {
        &self.ctx
    }

    // ------------------------------------------------------------------
    // Yan panel
    // ------------------------------------------------------------------

    fn wire_sidebar(self: &Rc<Self>, toggle: &ToggleButton) {
        let w = self.clone();
        toggle.connect_toggled(move |b| {
            w.sidebar_rev.set_reveal_child(b.is_active());
            w.save_sidebar();
        });
    }

    /// Kenar çubuğu görünürlüğü ve pencere boyutu (Shift gibi hatırlanır).
    fn save_sidebar(&self) {
        let hidden = !self.sidebar_rev.reveals_child();
        let maximized = self.widget.is_maximized();
        let (width, height) = self.widget.default_size();
        self.ctx.update_cfg(|c| {
            c.ui.sidebar_collapsed = hidden;
            c.ui.window_maximized = maximized;
            if !maximized && width > 0 && height > 0 {
                c.ui.window_width = width;
                c.ui.window_height = height;
            }
        });
    }

    // ------------------------------------------------------------------
    // Bağlantılar
    // ------------------------------------------------------------------

    fn wire_repos(
        &self,
        open_btn: Button,
        init_btn: Button,
        clone_btn: Button,
        remove_btn: Button,
        popover: gtk4::Popover,
    ) {
        let (ctx, paths, pop) = (self.ctx.clone(), self.repo_paths.clone(), popover.clone());
        self.repo_list.connect_row_activated(move |_, row| {
            let Some(path) = paths.borrow().get(row.index() as usize).cloned() else {
                return;
            };
            pop.popdown();
            if ctx.repo_path.borrow().as_deref() != Some(path.as_str()) {
                *ctx.repo_path.borrow_mut() = Some(path);
                ctx.emit(AppEvent::ReposChanged);
                ctx.emit(AppEvent::RefreshAll);
            }
        });

        let (ctx, pop) = (self.ctx.clone(), popover.clone());
        open_btn.connect_clicked(move |_| {
            pop.popdown();
            let ctx2 = ctx.clone();
            dialogs::choose_folder(ctx.parent().as_ref(), "Depo klasörü seç", move |path| {
                // Depo açma (keşif) disk taraması yapabilir: arka planda.
                let ctx3 = ctx2.clone();
                let p = path.clone();
                ctx2.run_bg(
                    move || branch_core::repo::open(&p).map(|r| r.workdir().map(|w| w.to_string_lossy().trim_end_matches('/').to_string())),
                    move |r| match r {
                        Ok(Some(root)) => ctx3.emit(AppEvent::OpenRepo(root)),
                        Ok(None) => ctx3.say("çıplak (bare) depolar desteklenmiyor"),
                        Err(_) => {
                            let ctx4 = ctx3.clone();
                            let default_branch = ctx3.cfg.borrow().git.default_branch.clone();
                            dialogs::confirm(
                                ctx3.parent().as_ref(),
                                "Git deposu değil",
                                &format!("{path}\nbir git deposu değil. Burada yeni bir depo oluşturulsun mu?"),
                                move || match branch_core::repo::init(&path, &default_branch) {
                                    Ok(_) => ctx4.emit(AppEvent::OpenRepo(path)),
                                    Err(e) => dialogs::show_error(&ctx4, &e.into(), None),
                                },
                            );
                        }
                    },
                );
            });
        });
        let (ctx, pop) = (self.ctx.clone(), popover.clone());
        init_btn.connect_clicked(move |_| {
            pop.popdown();
            github::init_dialog(&ctx);
        });
        let (ctx, pop) = (self.ctx.clone(), popover.clone());
        clone_btn.connect_clicked(move |_| {
            pop.popdown();
            github::clone_dialog(&ctx);
        });
        let (ctx, pop) = (self.ctx.clone(), popover);
        remove_btn.connect_clicked(move |_| {
            pop.popdown();
            let Some(path) = ctx.repo_path.borrow().clone() else { return };
            let ctx2 = ctx.clone();
            dialogs::confirm(
                ctx.parent().as_ref(),
                "Depoyu listeden çıkar",
                &format!("{path}\nyalnızca Branch listesinden çıkarılacak; diskteki dosyalara dokunulmaz."),
                move || {
                    ctx2.update_cfg(|c| {
                        c.remove_repo(&path);
                        if c.ui.last_repo.as_deref() == Some(path.as_str()) {
                            c.ui.last_repo = None;
                        }
                    });
                    *ctx2.repo_path.borrow_mut() = None;
                    ctx2.emit(AppEvent::ReposChanged);
                    ctx2.emit(AppEvent::RefreshAll);
                },
            );
        });
    }

    fn wire_actions(
        &self,
        undo_btn: Button,
        fetch_btn: Button,
        pull_btn: Button,
        account_btn: Button,
        settings_btn: Button,
        cancel_btn: Button,
    ) {
        let ctx = self.ctx.clone();
        undo_btn.connect_clicked(move |_| dialogs::undo_dialog(&ctx));
        let ctx = self.ctx.clone();
        fetch_btn.connect_clicked(move |_| do_fetch(&ctx, false));
        let ctx = self.ctx.clone();
        pull_btn.connect_clicked(move |_| do_pull(&ctx));
        let ctx = self.ctx.clone();
        self.push_btn.connect_clicked(move |_| do_push(&ctx, false));
        let ctx = self.ctx.clone();
        self.publish_btn
            .connect_clicked(move |_| github::publish_dialog(&ctx));
        let ctx = self.ctx.clone();
        account_btn.connect_clicked(move |_| github::account_dialog(&ctx));
        let ctx = self.ctx.clone();
        settings_btn.connect_clicked(move |_| crate::ui::prefs::open(&ctx));
        let ctx = self.ctx.clone();
        cancel_btn.connect_clicked(move |_| {
            ctx.cancel_running();
            ctx.say("iptal ediliyor…");
        });
    }

    fn wire_shortcuts(self: &Rc<Self>, app: &gtk4::Application, sidebar_btn: &ToggleButton) {
        let add = |name: &str, accels: &[&str], f: Box<dyn Fn()>| {
            let action = gtk4::gio::SimpleAction::new(name, None);
            action.connect_activate(move |_, _| f());
            self.widget.add_action(&action);
            if !accels.is_empty() {
                app.set_accels_for_action(&format!("win.{name}"), accels);
            }
        };
        let ctx = self.ctx.clone();
        add(
            "undo",
            &["<Control>z"],
            Box::new(move || dialogs::undo_dialog(&ctx)),
        );
        let ctx = self.ctx.clone();
        add(
            "refresh",
            &["F5", "<Control>r"],
            Box::new(move || ctx.emit(AppEvent::RefreshAll)),
        );
        let ctx = self.ctx.clone();
        add(
            "push",
            &["<Control>p"],
            Box::new(move || do_push(&ctx, false)),
        );
        let ctx = self.ctx.clone();
        add(
            "pull",
            &["<Control><Shift>p"],
            Box::new(move || do_pull(&ctx)),
        );
        let ctx = self.ctx.clone();
        add(
            "fetch",
            &["<Control><Shift>f"],
            Box::new(move || do_fetch(&ctx, false)),
        );
        let ctx = self.ctx.clone();
        add(
            "preferences",
            &["<Control>comma"],
            Box::new(move || crate::ui::prefs::open(&ctx)),
        );
        let b = sidebar_btn.clone();
        add(
            "toggle-sidebar",
            &["F9"],
            Box::new(move || b.set_active(!b.is_active())),
        );
        let ctx = self.ctx.clone();
        add(
            "open-repo",
            &["<Control>o"],
            Box::new(move || github::clone_dialog(&ctx)),
        );
        let w = self.clone();
        add(
            "shortcuts",
            &["<Control>question", "<Control>slash"],
            Box::new(move || shortcuts_window(&w.widget)),
        );
        let w = self.clone();
        add("about", &[], Box::new(move || about_dialog(&w.widget)));
        for (i, (name, _, _)) in PAGES.iter().enumerate() {
            let s = self.stack.clone();
            let n = name.to_string();
            add(
                &format!("tab{i}"),
                &[&format!("<Alt>{}", i + 1)],
                Box::new(move || s.set_visible_child_name(&n)),
            );
        }
    }

    // ------------------------------------------------------------------
    // Olay işleme
    // ------------------------------------------------------------------

    fn handle_event(&self, ev: AppEvent) {
        match ev {
            AppEvent::JobDone => self.ctx.job_finished(),
            AppEvent::ReposChanged => self.rebuild_repos(),
            AppEvent::RefreshAll => {
                self.watch_full.set(false);
                self.refresh_all()
            }
            AppEvent::StatusRefresh => {
                self.refresh_status();
            }
            AppEvent::OpenRepo(path) => {
                let name = std::path::Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone());
                self.ctx.update_cfg(|c| c.add_repo(name, path.clone()));
                *self.ctx.repo_path.borrow_mut() = Some(path);
                self.rebuild_repos();
                self.refresh_all();
            }
            AppEvent::StatusLoaded(r) => {
                match r {
                    Ok(st) => {
                        self.changes.show_status(&st);
                        self.lanes.show_status(&st);
                        self.update_header(&st);
                    }
                    Err(e) => {
                        self.changes.clear();
                        self.lanes.clear();
                        self.set_sync("error", "Durum alınamadı", &e);
                    }
                }
                if self.status_job.end() {
                    self.refresh_status();
                }
            }
            AppEvent::BranchesLoaded(r) => {
                match r {
                    Ok(list) => {
                        self.set_count(3, list.local.len());
                        self.branches.show(&list)
                    }
                    Err(e) => {
                        self.branches.clear();
                        self.toaster.show(&format!("dallar alınamadı: {e}"));
                    }
                }
                if self.branches_job.end() {
                    self.refresh_branches();
                }
            }
            AppEvent::DiffLoaded { target, result } => match result {
                Ok(f) => self.changes.show_diff(&target, &f),
                Err(e) => self.changes.diff.show_placeholder(&e),
            },
            AppEvent::OpDone { what, result } => match result {
                Ok(()) => {
                    self.notify(&format!("✓ {what} tamamlandı"));
                    self.refresh_all();
                }
                Err(e) => {
                    self.sync_line.set_text(&format!("✗ {what} başarısız"));
                    dialogs::show_error(&self.ctx, &e, None);
                    self.refresh_all();
                }
            },
            AppEvent::Message { text, refresh } => {
                self.notify(&text);
                if refresh {
                    self.refresh_all();
                    self.update_account();
                }
            }
            AppEvent::Conflict { paths } => {
                self.notify(&format!("{} dosyada çakışma — çözüm gerekli", paths.len()));
                self.refresh_all();
                dialogs::conflict_resolver(&self.ctx);
            }
            AppEvent::Watch(change) => self.on_watch(change),
            AppEvent::WatchMode(mode) => {
                self.watch_mode.set(Some(mode));
                self.sync_dot.set_tooltip_text(Some(&match mode {
                    WatchMode::Full { dirs } => format!("Canlı izleniyor ({dirs} klasör)"),
                    WatchMode::GitOnly { dirs } if dirs > 0 => {
                        format!("Depo çok büyük ({dirs}+ klasör): yalnız .git izleniyor; dosyalar pencere odağında yenilenir")
                    }
                    WatchMode::GitOnly { .. } => "Yalnız .git izleniyor".to_string(),
                }));
            }
            AppEvent::FileHistory(path) => {
                self.history.show_file_history(&path);
                self.stack.set_visible_child_name("history");
            }
            AppEvent::PrefsChanged => self.apply_prefs(),
            AppEvent::Progress(p) => match p {
                Some((text, frac)) => {
                    self.progress_row.set_visible(true);
                    self.sync_line.set_text(&text);
                    match frac {
                        Some(f) => self.progress.set_fraction(f.clamp(0.0, 1.0)),
                        None => self.progress.pulse(),
                    }
                }
                None => self.progress_row.set_visible(false),
            },
        }
    }

    /// Toast + durum kartının son satırı.
    fn notify(&self, text: &str) {
        self.sync_line.set_text(text);
        // Süreç iletileri ("getiriliyor…") yalnız kartta, sonuçlar toast'ta.
        if !text.ends_with('…') {
            self.toaster.show(text);
        }
    }

    fn set_sync(&self, state: &str, title: &str, line: &str) {
        for c in ["online", "busy", "error"] {
            self.sync_dot.remove_css_class(c);
        }
        if !state.is_empty() {
            self.sync_dot.add_css_class(state);
        }
        self.sync_title.set_text(title);
        if !self.progress_row.is_visible() {
            self.sync_line.set_text(line);
        }
    }

    fn set_count(&self, i: usize, n: usize) {
        let c = &self.nav[i].count;
        c.set_text(&if n > 999 {
            "999+".into()
        } else {
            n.to_string()
        });
        c.set_visible(n > 0);
        self.update_chip();
    }

    fn update_chip(&self) {
        let name = self
            .stack
            .visible_child_name()
            .map(|n| n.to_string())
            .unwrap_or_default();
        let i = PAGES.iter().position(|(n, _, _)| *n == name).unwrap_or(0);
        let t = self.nav[i].count.text();
        self.page_chip.set_visible(!t.is_empty() && t != "0");
        self.page_chip.set_text(&t);
    }

    // ------------------------------------------------------------------
    // Yenileme (birleştirilmiş)
    // ------------------------------------------------------------------

    fn refresh_all(&self) {
        self.issues.invalidate();
        self.pulls.invalidate();
        let path = self.ctx.repo_path.borrow().clone();
        self.ensure_watcher(path.as_deref());
        if path.is_none() {
            self.repo_name.set_text("Depo seçilmedi");
            self.repo_sub.set_text("eklemek için tıklayın");
            self.changes.clear();
            self.lanes.clear();
            self.history
                .clear("Kenar çubuğundaki depo seçiciden bir depo seçin ya da ekleyin");
            self.branches.clear();
            self.publish_btn.set_visible(false);
            for i in 0..self.nav.len() {
                self.set_count(i, 0);
            }
            self.set_sync(
                "",
                "Depo yok",
                "Başlamak için depo seçiciden bir depo ekleyin, oluşturun ya da klonlayın.",
            );
            return;
        }
        self.refresh_status();
        self.history.refresh();
        self.refresh_branches();
        match self.stack.visible_child_name().as_deref() {
            Some("issues") => self.issues.ensure_loaded(),
            Some("pulls") => self.pulls.ensure_loaded(),
            _ => {}
        }
    }

    fn refresh_status(&self) {
        if self.ctx.repo_path.borrow().is_none() || !self.status_job.begin() {
            return;
        }
        self.last_refresh.set(Some(Instant::now()));
        let repo = self.ctx.repo_or_err();
        let limit = self.ctx.prefs().count_limit;
        self.ctx.spawn(move || {
            AppEvent::StatusLoaded(
                repo.and_then(|r| branch_core::status::status_with_limit(&r, limit))
                    .map_err(|e| e.to_string()),
            )
        });
    }

    fn refresh_branches(&self) {
        if self.ctx.repo_path.borrow().is_none() || !self.branches_job.begin() {
            return;
        }
        let repo = self.ctx.repo_or_err();
        self.ctx.spawn(move || {
            AppEvent::BranchesLoaded(
                repo.and_then(|r| branch_core::branches::list(&r))
                    .map_err(|e| e.to_string()),
            )
        });
    }

    // ------------------------------------------------------------------
    // Dosya izleyici
    // ------------------------------------------------------------------

    fn ensure_watcher(&self, path: Option<&str>) {
        if self.watched_path.borrow().as_deref() == path {
            return;
        }
        *self.watched_path.borrow_mut() = path.map(|s| s.to_string());
        self.watcher.borrow_mut().take(); // eskisini durdur
        self.watch_mode.set(None);
        // Depo değişti: geçmiş kipini ve son depoyu güncelle.
        self.history.reset();
        if let Some(p) = path {
            self.ctx
                .update_cfg(|c| c.ui.last_repo = Some(p.to_string()));
        }
        let Some(path) = path else { return };
        let prefs = self.ctx.prefs();
        if prefs.watcher == "off" {
            self.sync_dot
                .set_tooltip_text(Some("Dosya izleyici kapalı (Tercihler → Gelişmiş)"));
            return;
        }
        let limit = if prefs.watcher == "on" {
            200_000
        } else {
            prefs.watch_dir_limit
        };
        let Ok(repo) = branch_core::repo::open(path) else {
            return;
        };
        let Some(workdir) = repo.workdir().map(|w| w.to_path_buf()) else {
            return;
        };
        let gitdir = repo.path().to_path_buf();
        let tx1 = self.ctx.tx.clone();
        let tx2 = self.ctx.tx.clone();
        match branch_core::watch::watch(
            &workdir,
            &gitdir,
            limit,
            true,
            move |m| {
                let _ = tx1.send_blocking(AppEvent::WatchMode(m));
            },
            move |c| {
                let _ = tx2.send_blocking(AppEvent::Watch(c));
            },
        ) {
            Ok(w) => *self.watcher.borrow_mut() = Some(w),
            Err(e) => eprintln!("izleyici: {e}"),
        }
    }

    fn on_watch(&self, change: Change) {
        if change == Change::GitState {
            self.watch_full.set(true);
        }
        if let Some(id) = self.watch_debounce.borrow_mut().take() {
            id.remove();
        }
        let tx = self.ctx.tx.clone();
        let full = self.watch_full.get();
        let slot = self.watch_debounce.clone();
        // Olaylar 450 ms durulunca tek yenileme; .git değiştiyse tam yenileme.
        // Zamanlayıcı kendi kimliğini temizler: tetiklenmiş bir kaynağı
        // remove() etmek glib-rs'te paniğe (çökmeye) yol açar.
        let id = glib::timeout_add_local_once(Duration::from_millis(450), move || {
            slot.borrow_mut().take();
            let _ = tx.send_blocking(if full {
                AppEvent::RefreshAll
            } else {
                AppEvent::StatusRefresh
            });
        });
        *self.watch_debounce.borrow_mut() = Some(id);
    }

    // ------------------------------------------------------------------
    // Tercihler / otomatik getirme / çökme günlüğü
    // ------------------------------------------------------------------

    fn apply_prefs(&self) {
        crate::ui::app::apply_look(&self.ctx.cfg.borrow());
        self.changes.prefs_changed();
        self.restart_auto_fetch();
        // İzleyici tercihi değişmiş olabilir: yeniden kur.
        let path = self.watched_path.borrow_mut().take();
        self.ensure_watcher(path.as_deref());
        self.refresh_all();
    }

    fn restart_auto_fetch(&self) {
        if let Some(id) = self.auto_fetch.borrow_mut().take() {
            id.remove();
        }
        let minutes = self.ctx.prefs().auto_fetch_minutes;
        if minutes == 0 {
            return;
        }
        let ctx = self.ctx.clone();
        let id = glib::timeout_add_seconds_local(minutes * 60, move || {
            if ctx.repo_path.borrow().is_some() && ctx.cancel.borrow().is_none() {
                do_fetch(&ctx, true);
            }
            glib::ControlFlow::Continue
        });
        *self.auto_fetch.borrow_mut() = Some(id);
    }

    fn check_crash_log(&self) {
        let dir = branch_core::config::state_dir();
        let marker = dir.join("crash.pending");
        if marker.exists() {
            let _ = std::fs::remove_file(&marker);
            self.toaster.show(&format!(
                "Önceki oturum beklenmedik şekilde kapandı — ayrıntılar: {}",
                dir.join("crash.log").display()
            ));
        }
    }

    // ------------------------------------------------------------------
    // Başlık, hesap, depo listesi
    // ------------------------------------------------------------------

    fn update_header(&self, st: &branch_core::status::RepoStatus) {
        let path = self.ctx.repo_path.borrow().clone().unwrap_or_default();
        let name = std::path::Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        self.repo_name.set_text(&name);
        let branch = st.branch.clone().unwrap_or_else(|| "ayrık HEAD".into());
        self.repo_sub.set_text(&format!("⎇ {branch}"));

        let n = st.entries.len();
        self.set_count(0, n);
        let lanes = self
            .ctx
            .repo()
            .and_then(|r| r.ok())
            .map(|r| branch_core::lanes::load(&r).lanes.len())
            .unwrap_or(0);
        self.set_count(1, lanes);
        self.set_count(2, self.history.len());

        let push_label = if st.ahead > 0 {
            format!("İt ↑{}", st.ahead)
        } else {
            "İt".to_string()
        };
        if let Some(b) = self.push_btn.child().and_downcast::<GtkBox>()
            && let Some(l) = b.last_child().and_downcast::<Label>()
        {
            l.set_text(&push_label);
        }
        let has_remote = self
            .ctx
            .repo()
            .and_then(|r| r.ok())
            .map(|r| r.remotes().map(|rs| !rs.is_empty()).unwrap_or(false))
            .unwrap_or(false);
        self.publish_btn.set_visible(!has_remote);

        // Otomatik getirme sonrası yeni commit bildirimi.
        if st.behind > self.last_behind.get() && st.behind > 0 {
            self.ctx.desktop_notify(
                "Branch",
                &format!("{name}: uzakta {} yeni commit var", st.behind),
            );
        }
        self.last_behind.set(st.behind);

        let changes = if n == 0 {
            "çalışma dizini temiz".to_string()
        } else {
            format!("{n} değişiklik")
        };
        if st.in_merge {
            let what = match st.state.as_str() {
                "rebase" => "rebase",
                "cherry_pick" => "cherry-pick",
                "revert" => "revert",
                _ => "birleştirme",
            };
            self.set_sync(
                "busy",
                &format!("{branch} · {what}"),
                &format!("Çakışmaları çözüp tamamlayın · {changes}"),
            );
        } else if !has_remote {
            self.set_sync(
                "",
                &format!("{branch} · yerel"),
                &format!("Uzak adres yok — Yayınla ile GitHub'a gönderin · {changes}"),
            );
        } else if st.upstream.is_none() {
            self.set_sync(
                "busy",
                &format!("{branch} · itilmedi"),
                &format!("Dal henüz uzakta yok · {changes}"),
            );
        } else if st.ahead == 0 && st.behind == 0 {
            self.set_sync("online", &format!("{branch} · güncel"), &changes);
        } else {
            self.set_sync(
                "busy",
                &format!("{branch}  ↑{} ↓{}", st.ahead, st.behind),
                &changes,
            );
        }
    }

    fn update_account(&self) {
        let user = self.ctx.cfg.borrow().github.username.clone();
        self.account_label
            .set_text(&match (user, branch_core::github::auth::has_token()) {
                (Some(u), true) => u,
                (_, true) => "GitHub hesabı".into(),
                _ => "GitHub'a giriş yap".into(),
            });
    }

    fn rebuild_repos(&self) {
        while let Some(row) = self.repo_list.first_child() {
            self.repo_list.remove(&row);
        }
        let repos = self.ctx.cfg.borrow().repos.clone();
        let current = self.ctx.repo_path.borrow().clone();
        *self.repo_paths.borrow_mut() = repos.iter().map(|r| r.path.clone()).collect();
        if repos.is_empty() {
            let l = Label::builder()
                .label("Henüz depo yok")
                .css_classes(["dim"])
                .margin_top(8)
                .margin_bottom(8)
                .build();
            let row = gtk4::ListBoxRow::builder()
                .child(&l)
                .activatable(false)
                .selectable(false)
                .build();
            self.repo_list.append(&row);
        }
        let home = std::env::var("HOME").unwrap_or_default();
        for r in &repos {
            let missing = !std::path::Path::new(&r.path).exists();
            let row_box = GtkBox::new(Orientation::Horizontal, 10);
            let tile =
                gtk4::Image::from_icon_name(if missing { icons::WARNING } else { icons::REPO });
            tile.add_css_class("repo-tile");
            tile.set_valign(gtk4::Align::Center);
            if missing {
                tile.add_css_class("missing");
            }
            let col = GtkBox::new(Orientation::Vertical, 0);
            col.set_hexpand(true);
            col.append(
                &Label::builder()
                    .label(&r.name)
                    .xalign(0.0)
                    .css_classes(["heading"])
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .build(),
            );
            col.append(
                &Label::builder()
                    .label(r.path.replacen(&home, "~", 1))
                    .xalign(0.0)
                    .css_classes(["dim", "caption"])
                    .ellipsize(gtk4::pango::EllipsizeMode::Middle)
                    .build(),
            );
            row_box.append(&tile);
            row_box.append(&col);
            if current.as_deref() == Some(r.path.as_str()) {
                row_box.append(&gtk4::Image::from_icon_name(icons::CHECK));
            }
            let row = gtk4::ListBoxRow::builder()
                .child(&row_box)
                .tooltip_text(&r.path)
                .build();
            self.repo_list.append(&row);
        }
        self.repo_tile.remove_css_class("missing");
        match current {
            None => {
                if let Some(first) = repos.first() {
                    *self.ctx.repo_path.borrow_mut() = Some(first.path.clone());
                    self.ctx.emit(AppEvent::ReposChanged);
                    self.ctx.emit(AppEvent::RefreshAll);
                }
            }
            Some(p) if !std::path::Path::new(&p).exists() => {
                self.repo_tile.add_css_class("missing")
            }
            _ => {}
        }
    }
}

/// Başlık çubuğunu uygulama mı çizsin (Shift ile aynı kural): Ayarlar'daki
/// seçim, yoksa GNOME benzeri masaüstlerinde evet.
fn use_client_side_decorations(pref: &str) -> bool {
    if let Ok(v) = std::env::var("BRANCH_CSD") {
        return v == "1" || v.eq_ignore_ascii_case("true");
    }
    match pref {
        "app" => return true,
        "desktop" => return false,
        _ => {}
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_lowercase();
    desktop.split(':').any(|d| {
        matches!(
            d,
            "gnome"
                | "gnome-classic"
                | "gnome-flashback"
                | "pantheon"
                | "budgie"
                | "budgie-desktop"
                | "unity"
                | "cosmic"
                | "phosh"
        )
    })
}

// ----------------------------------------------------------------------
// Hakkında ve kısayollar
// ----------------------------------------------------------------------

fn about_dialog(parent: &ApplicationWindow) {
    let dlg = gtk4::AboutDialog::builder()
        .program_name("Branch")
        .logo_icon_name(branch_core::config::APP_ID)
        .version(env!("CARGO_PKG_VERSION"))
        .comments("Linux için Git ve GitHub istemcisi: klasik Git iş akışları, sanal dallar, Pull Request ve Issues.")
        .license_type(gtk4::License::MitX11)
        .website("https://github.com/ensignalp/branch")
        .website_label("Proje sayfası")
        .authors(vec!["Ensignsoft".to_string()])
        .modal(true)
        .transient_for(parent)
        .css_classes(["branch-dialog"])
        .build();
    dlg.add_credit_section("İkonlar", &["Phosphor Icons (MIT)"]);
    dlg.present();
}

const SHORTCUTS_UI: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<interface>
  <object class="GtkShortcutsWindow" id="win">
    <property name="modal">1</property>
    <child>
      <object class="GtkShortcutsSection">
        <property name="section-name">genel</property>
        <child>
          <object class="GtkShortcutsGroup">
            <property name="title">Genel</property>
            <child><object class="GtkShortcutsShortcut"><property name="title">Tercihler</property><property name="accelerator">&lt;Control&gt;comma</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title">Kenar çubuğunu göster / gizle</property><property name="accelerator">&lt;Control&gt;b</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title">Yenile</property><property name="accelerator">F5</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title">İşlem geçmişi / geri al</property><property name="accelerator">&lt;Control&gt;z</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title">Depo klonla</property><property name="accelerator">&lt;Control&gt;o</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title">Sayfalar arası geçiş</property><property name="accelerator">&lt;Alt&gt;1...6</property></object></child>
          </object>
        </child>
        <child>
          <object class="GtkShortcutsGroup">
            <property name="title">Senkronizasyon</property>
            <child><object class="GtkShortcutsShortcut"><property name="title">Getir (fetch)</property><property name="accelerator">&lt;Control&gt;&lt;Shift&gt;f</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title">Çek (pull)</property><property name="accelerator">&lt;Control&gt;&lt;Shift&gt;p</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title">İt (push)</property><property name="accelerator">&lt;Control&gt;p</property></object></child>
          </object>
        </child>
        <child>
          <object class="GtkShortcutsGroup">
            <property name="title">Değişiklikler</property>
            <child><object class="GtkShortcutsShortcut"><property name="title">Seçilenleri aşamala / çıkar</property><property name="accelerator">space</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title">Seçilenleri geri at</property><property name="accelerator">Delete</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title">Commit</property><property name="accelerator">&lt;Control&gt;Return</property></object></child>
          </object>
        </child>
      </object>
    </child>
  </object>
</interface>"#;

fn shortcuts_window(parent: &ApplicationWindow) {
    let b = gtk4::Builder::from_string(SHORTCUTS_UI);
    if let Some(w) = b.object::<gtk4::ShortcutsWindow>("win") {
        w.set_transient_for(Some(parent));
        w.present();
    }
}

// ----------------------------------------------------------------------
// Senkronizasyon eylemleri (hata diyaloğundan "Yeniden dene" ile çağrılır)
// ----------------------------------------------------------------------

fn remote_name(repo: &git2::Repository) -> branch_core::Result<String> {
    branch_core::repo::summary(repo)?
        .remote_name
        .ok_or_else(|| {
            branch_core::BranchError::msg(
                "bu deponun uzak adresi yok — önce “Yayınla” ile GitHub'a gönderin",
            )
        })
}

/// İlerlemeyi ana döngüye en fazla 10 kez/sn gönderen geri çağırma.
fn progress_sender(
    tx: async_channel::Sender<AppEvent>,
    label: &'static str,
) -> impl Fn(branch_core::sync::SyncProgress) {
    let last = std::cell::Cell::new(Instant::now() - Duration::from_secs(1));
    move |p| {
        if last.get().elapsed() < Duration::from_millis(100) {
            return;
        }
        last.set(Instant::now());
        let frac = (p.total_objects > 0).then(|| p.objects as f64 / p.total_objects as f64);
        let text = if p.total_objects > 0 {
            format!("{label}… {} / {} nesne", p.objects, p.total_objects)
        } else {
            format!("{label}…")
        };
        let _ = tx.send_blocking(AppEvent::Progress(Some((text, frac))));
    }
}

fn finish_network(ctx: &SharedCtx) {
    ctx.cancel.borrow_mut().take();
    ctx.emit(AppEvent::Progress(None));
}

/// `silent`: otomatik getirme — hata diyaloğu açmaz, yalnız durum satırına yazar.
fn do_fetch(ctx: &SharedCtx, silent: bool) {
    if ctx.cancel.borrow().is_some() {
        return ctx.say("başka bir ağ işlemi sürüyor");
    }
    let repo = ctx.repo_or_err();
    let ctx2 = ctx.clone();
    let cancel = ctx.begin_cancellable();
    let tx = ctx.tx.clone();
    ctx.emit(AppEvent::Progress(Some(("getiriliyor…".into(), None))));
    ctx.run_bg(
        move || {
            let report = progress_sender(tx, "getiriliyor");
            repo.and_then(|mut repo| {
                let remote = remote_name(&repo)?;
                branch_core::sync::fetch_with(&mut repo, &remote, Some(&report), Some(&cancel))
            })
            .map_err(UiError::from)
        },
        move |r| {
            finish_network(&ctx2);
            match r {
                Ok(p) if !silent => ctx2.emit(AppEvent::Message {
                    text: format!("✓ getirildi ({} nesne)", p.objects),
                    refresh: true,
                }),
                Ok(_) => ctx2.emit(AppEvent::RefreshAll),
                Err(e) if silent => ctx2.emit(AppEvent::Message {
                    text: format!("otomatik getirme başarısız: {}", e.msg),
                    refresh: false,
                }),
                Err(e) => dialogs::show_error(
                    &ctx2,
                    &e,
                    Some(Rc::new({
                        let c = ctx2.clone();
                        move || do_fetch(&c, false)
                    })),
                ),
            }
        },
    );
}

fn do_pull(ctx: &SharedCtx) {
    if ctx.cancel.borrow().is_some() {
        return ctx.say("başka bir ağ işlemi sürüyor");
    }
    let repo = ctx.repo_or_err();
    let ctx2 = ctx.clone();
    let cancel = ctx.begin_cancellable();
    let tx = ctx.tx.clone();
    let ff_only = ctx.cfg.borrow().git.pull_strategy == "ff-only";
    ctx.emit(AppEvent::Progress(Some(("çekiliyor…".into(), None))));
    ctx.run_bg(
        move || {
            let report = progress_sender(tx, "çekiliyor");
            repo.and_then(|mut repo| {
                let remote = remote_name(&repo)?;
                branch_core::sync::pull_with(&mut repo, &remote, ff_only, Some(&report), Some(&cancel))
            })
        },
        move |r| {
            finish_network(&ctx2);
            use branch_core::sync::PullOutcome::*;
            match r {
                Ok(UpToDate) => ctx2.emit(AppEvent::Message { text: "her şey güncel".into(), refresh: true }),
                Ok(FastForwarded) => ctx2.emit(AppEvent::Message { text: "✓ çekildi (fast-forward)".into(), refresh: true }),
                Ok(MergeStarted { conflicts }) if conflicts.is_empty() => ctx2.emit(AppEvent::Message {
                    text: "değişiklikler birleştirildi — Değişiklikler sayfasından birleştirmeyi tamamlayın".into(),
                    refresh: true,
                }),
                Ok(MergeStarted { conflicts }) => ctx2.emit(AppEvent::Conflict { paths: conflicts }),
                Err(branch_core::BranchError::Conflict { paths }) => ctx2.emit(AppEvent::Conflict { paths }),
                Err(e) => dialogs::show_error(&ctx2, &e.into(), Some(Rc::new({
                    let c = ctx2.clone();
                    move || do_pull(&c)
                }))),
            }
        },
    );
}

/// Push: upstream yoksa bağlar; uzak daha ileriyse açık onayla zorla itmeyi
/// önerir (Tercihler'e göre güvenli/lease kipinde).
fn do_push(ctx: &SharedCtx, force: bool) {
    if ctx.cancel.borrow().is_some() {
        return ctx.say("başka bir ağ işlemi sürüyor");
    }
    let repo = ctx.repo_or_err();
    let ctx2 = ctx.clone();
    let lease = ctx.cfg.borrow().git.force_with_lease;
    let cancel = ctx.begin_cancellable();
    ctx.emit(AppEvent::Progress(Some((
        if force {
            "zorla itiliyor…"
        } else {
            "itiliyor…"
        }
        .into(),
        None,
    ))));
    ctx.run_bg(
        move || {
            let _ = cancel.load(Ordering::Relaxed);
            repo.and_then(|mut repo| {
                let remote = remote_name(&repo)?;
                let branch = {
                    let head = repo.head().map_err(|_| branch_core::BranchError::msg("itilecek commit yok"))?;
                    if !head.is_branch() {
                        return Err(branch_core::BranchError::msg("ayrık HEAD itilemez — önce bir dala geçin"));
                    }
                    head.shorthand().unwrap_or("main").to_string()
                };
                let has_upstream = repo.branch_upstream_name(&format!("refs/heads/{branch}")).is_ok();
                branch_core::sync::push_with(&mut repo, &remote, &branch, !has_upstream, force, lease)?;
                Ok(branch)
            })
            .map_err(UiError::from)
        },
        move |r| {
            finish_network(&ctx2);
            match r {
                Ok(b) => {
                    ctx2.desktop_notify("Branch", &format!("{b} itildi"));
                    ctx2.emit(AppEvent::Message { text: format!("✓ {b} itildi"), refresh: true })
                }
                Err(e) if e.kind == ErrorKind::Permission && !force && e.msg.contains("reddedildi") => {
                    let ctx3 = ctx2.clone();
                    let mode = if lease {
                        "Güvenli zorla itme: uzaktaki dal siz son getirdiğinizden beri değiştiyse işlem durur."
                    } else {
                        "Zorla itme uzaktaki commit'lerin üzerine yazar ve diğer kişilerin işini kaybettirebilir."
                    };
                    let dlg_text = format!("{}\n\nÖnerilen: önce Çek (pull) yapın.\n\n{mode}", e.msg);
                    dialogs::confirm_destructive(ctx2.parent().as_ref(), "İtme reddedildi", &dlg_text, "Yine de zorla it", move || do_push(&ctx3, true));
                }
                Err(e) => dialogs::show_error(&ctx2, &e, Some(Rc::new({
                    let c = ctx2.clone();
                    move || do_push(&c, force)
                }))),
            }
        },
    );
}
