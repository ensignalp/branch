//! Ayarlar penceresi — Shift'in Ayarlar penceresinin (settings_page.rs)
//! düzeni: ortada segmentli sekmeler, kart gruplarında satırlar, segmentli
//! denetimler, vurgu kutucukları ve Hakkında sekmesi.
//!
//! Görünüm ayarları anında uygulanır. Davranış ayarları her değişiklikte
//! kaydedilir ve pencere kapanınca tek seferde uygulanır.

use crate::ui::app::{AppEvent, SharedCtx, apply_look, text_of};
use crate::ui::widgets::segmented;
use crate::ui::{dialogs, icons, theme};
use branch_core::AppConfig;
use gtk4::prelude::*;

const TABS: [(&str, &str); 6] = [
    ("appearance", "Görünüm"),
    ("behaviour", "Davranış"),
    ("git", "Git"),
    ("github", "GitHub"),
    ("advanced", "Gelişmiş"),
    ("about", "Hakkında"),
];

thread_local! {
    static OPEN: std::cell::RefCell<Option<gtk4::Window>> = const { std::cell::RefCell::new(None) };
}

/// Ayarlar'ı aç (zaten açıksa öne getir).
pub fn open(ctx: &SharedCtx) {
    open_tab(ctx, "appearance");
}

/// Belirli bir sekmeyle aç ("about" vb.).
pub fn open_tab(ctx: &SharedCtx, tab: &str) {
    if let Some(w) = OPEN.with(|o| o.borrow().clone()) {
        w.present();
        return;
    }
    let win = gtk4::Window::builder()
        .title("Ayarlar")
        .modal(true)
        .destroy_with_parent(true)
        .default_width(740)
        .default_height(660)
        .css_classes(["branch-dialog", "settings-dialog"])
        .build();
    if let Some(p) = ctx.parent() {
        win.set_transient_for(Some(&p));
    }

    let stack = gtk4::Stack::builder()
        .transition_type(gtk4::StackTransitionType::SlideLeftRight)
        .transition_duration(240)
        .vexpand(true)
        .build();
    let st = stack.clone();
    let start = TABS.iter().position(|t| t.0 == tab).unwrap_or(0);
    let tabs = segmented(&TABS.map(|t| t.1), start, move |i| {
        st.set_visible_child_name(TABS[i].0)
    });
    tabs.add_css_class("tabs");
    tabs.set_halign(gtk4::Align::Center);

    stack.add_named(&scroll(&appearance_page(ctx)), Some("appearance"));
    stack.add_named(&scroll(&behaviour_page(ctx)), Some("behaviour"));
    stack.add_named(&scroll(&git_page(ctx)), Some("git"));
    stack.add_named(&scroll(&github_page(ctx, &win)), Some("github"));
    stack.add_named(&scroll(&advanced_page(ctx, &win)), Some("advanced"));
    stack.add_named(&scroll(&about_page(&win)), Some("about"));
    stack.set_visible_child_name(TABS[start].0);

    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .css_classes(["dialog-body"])
        .build();
    let hb = gtk4::HeaderBar::new();
    hb.set_title_widget(Some(
        &gtk4::Label::builder()
            .label("Ayarlar")
            .css_classes(["heading"])
            .build(),
    ));
    win.set_titlebar(Some(&hb));
    tabs.set_margin_top(4);
    tabs.set_margin_bottom(4);
    body.append(&tabs);
    body.append(&stack);
    win.set_child(Some(&body));

    let ctx2 = ctx.clone();
    win.connect_close_request(move |_| {
        OPEN.with(|o| o.borrow_mut().take());
        ctx2.emit(AppEvent::PrefsChanged);
        glib::Propagation::Proceed
    });
    let esc = gtk4::EventControllerKey::new();
    let w = win.clone();
    esc.connect_key_pressed(move |_, key, _, _| {
        if key == gtk4::gdk::Key::Escape {
            w.close();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    win.add_controller(esc);
    OPEN.with(|o| *o.borrow_mut() = Some(win.clone()));
    win.present();
}

// ---------------------------------------------------------------------------
// Yapı taşları (Shift settings_page.rs ile aynı)
// ---------------------------------------------------------------------------

struct Group {
    root: gtk4::Box,
    list: gtk4::Box,
}

fn group(title: &str) -> Group {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    root.append(
        &gtk4::Label::builder()
            .label(title)
            .xalign(0.0)
            .css_classes(["section-title"])
            .build(),
    );
    let list = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .css_classes(["card", "pref-group"])
        .build();
    root.append(&list);
    Group { root, list }
}

fn row(g: &Group, title: &str, subtitle: Option<&str>, control: &impl IsA<gtk4::Widget>) {
    let r = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(16)
        .css_classes(["pref-row"])
        .build();
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk4::Align::Center);
    text.append(
        &gtk4::Label::builder()
            .label(title)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["pref-title"])
            .build(),
    );
    if let Some(s) = subtitle {
        text.append(
            &gtk4::Label::builder()
                .label(s)
                .xalign(0.0)
                .wrap(true)
                .css_classes(["caption", "dim"])
                .build(),
        );
    }
    r.append(&text);
    control.set_valign(gtk4::Align::Center);
    r.append(control);
    g.list.append(&r);
}

fn page() -> gtk4::Box {
    gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(22)
        .margin_top(20)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build()
}

fn scroll(child: &gtk4::Box) -> gtk4::ScrolledWindow {
    gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vexpand(true)
        .child(child)
        .build()
}

/// Değişikliği kaydet; `look` ise görünümü hemen uygula.
fn save(ctx: &SharedCtx, look: bool, f: impl FnOnce(&mut AppConfig)) {
    ctx.update_cfg(f);
    if look {
        apply_look(&ctx.cfg.borrow());
    }
}

fn switch(
    ctx: &SharedCtx,
    active: bool,
    look: bool,
    on: impl Fn(&mut AppConfig, bool) + 'static,
) -> gtk4::Switch {
    let sw = gtk4::Switch::builder()
        .active(active)
        .valign(gtk4::Align::Center)
        .build();
    let ctx = ctx.clone();
    sw.connect_active_notify(move |w| {
        let v = w.is_active();
        save(&ctx, look, |c| on(c, v));
    });
    sw
}

fn seg(
    ctx: &SharedCtx,
    labels: &[&str],
    selected: usize,
    look: bool,
    on: impl Fn(&mut AppConfig, usize) + 'static,
) -> gtk4::Box {
    let ctx = ctx.clone();
    segmented(labels, selected, move |i| save(&ctx, look, |c| on(c, i)))
}

/// Birim etiketli sayı alanı ("%", "satır").
#[allow(clippy::too_many_arguments)]
fn number(
    ctx: &SharedCtx,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    unit: &str,
    look: bool,
    on: impl Fn(&mut AppConfig, f64) + 'static,
) -> gtk4::Box {
    let spin = gtk4::SpinButton::with_range(min, max, step);
    spin.set_value(value);
    spin.set_width_chars(6);
    let ctx = ctx.clone();
    spin.connect_value_changed(move |s| {
        let v = s.value();
        save(&ctx, look, |c| on(c, v));
    });
    let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    b.append(&spin);
    if !unit.is_empty() {
        b.append(
            &gtk4::Label::builder()
                .label(unit)
                .css_classes(["dim"])
                .build(),
        );
    }
    b
}

fn text_field(
    ctx: &SharedCtx,
    value: &str,
    placeholder: &str,
    on: impl Fn(&mut AppConfig, String) + 'static,
) -> gtk4::Entry {
    let e = gtk4::Entry::builder()
        .text(value)
        .placeholder_text(placeholder)
        .width_request(240)
        .build();
    let ctx = ctx.clone();
    e.connect_changed(move |e| {
        let v = e.text().trim().to_string();
        ctx.update_cfg(|c| on(c, v));
    });
    e
}

fn opt(s: String) -> Option<String> {
    if s.is_empty() { None } else { Some(s) }
}

fn pos<T: PartialEq>(items: &[T], v: &T, default: usize) -> usize {
    items.iter().position(|x| x == v).unwrap_or(default)
}

// ---------------------------------------------------------------------------
// Sekmeler
// ---------------------------------------------------------------------------

const THEME_MODES: [(&str, &str); 3] = [("system", "Sistem"), ("light", "Açık"), ("dark", "Koyu")];
const DENSITIES: [(&str, &str); 2] = [("comfortable", "Rahat"), ("compact", "Sıkı")];
const TITLEBARS: [(&str, &str); 3] = [
    ("auto", "Otomatik"),
    ("app", "Uygulama"),
    ("desktop", "Masaüstü"),
];

fn appearance_page(ctx: &SharedCtx) -> gtk4::Box {
    let cfg = ctx.cfg.borrow().clone();
    let p = page();
    let g = group("TEMA");
    row(
        &g,
        "Görünüm",
        Some("\"Sistem\" masaüstünün açık/koyu ayarını izler."),
        &seg(
            ctx,
            &THEME_MODES.map(|m| m.1),
            pos(&THEME_MODES.map(|m| m.0), &cfg.appearance.as_str(), 0),
            true,
            |c, i| c.appearance = THEME_MODES[i].0.into(),
        ),
    );
    row(
        &g,
        "Vurgu rengi",
        Some("İlki masaüstünün rengini kullanır (GNOME 47+, KDE Plasma 6)."),
        &accent_swatches(ctx, &cfg.ui.accent),
    );
    p.append(&g.root);

    let g = group("PENCERE VE KARTLAR");
    let radii: Vec<u32> = theme::RADII.iter().map(|r| r.0).collect();
    row(
        &g,
        "Pencere köşesi (px)",
        Some(
            "15 px GNOME uygulamalarıyla aynıdır. Yalnızca başlık çubuğunu Branch çizdiğinde geçerlidir.",
        ),
        &seg(
            ctx,
            &theme::RADII.map(|r| r.1),
            pos(&radii, &cfg.ui.window_radius, 3),
            true,
            |c, i| c.ui.window_radius = theme::RADII[i].0,
        ),
    );
    let cradii: Vec<u32> = theme::CARD_RADII.iter().map(|r| r.0).collect();
    row(
        &g,
        "Kart köşesi (px)",
        Some(
            "Kenar çubuğu, listeler ve sanal dal sütunları. Pencere köşesinden 3 px küçük seçmek köşeleri iç içe hizalar.",
        ),
        &seg(
            ctx,
            &theme::CARD_RADII.map(|r| r.1),
            pos(&cradii, &cfg.ui.card_radius, 3),
            true,
            |c, i| c.ui.card_radius = theme::CARD_RADII[i].0,
        ),
    );
    row(
        &g,
        "Yoğunluk",
        Some("\"Sıkı\" listelerde daha çok satır gösterir."),
        &seg(
            ctx,
            &DENSITIES.map(|d| d.1),
            usize::from(cfg.ui.density == "compact"),
            true,
            |c, i| c.ui.density = DENSITIES[i].0.into(),
        ),
    );
    row(
        &g,
        "Başlık çubuğu",
        Some(
            "Otomatik: GNOME benzeri masaüstlerinde Branch çizer. Yeniden başlatınca geçerli olur.",
        ),
        &seg(
            ctx,
            &TITLEBARS.map(|t| t.1),
            pos(&TITLEBARS.map(|t| t.0), &cfg.ui.titlebar.as_str(), 0),
            false,
            |c, i| c.ui.titlebar = TITLEBARS[i].0.into(),
        ),
    );
    row(
        &g,
        "Yazı boyutu",
        Some("Uygulama içi yazı ölçeği."),
        &number(
            ctx,
            cfg.ui.font_scale * 100.0,
            80.0,
            140.0,
            5.0,
            "%",
            true,
            |c, v| c.ui.font_scale = v / 100.0,
        ),
    );
    p.append(&g.root);

    let g = group("DİFF");
    let font = gtk4::FontDialogButton::new(Some(
        gtk4::FontDialog::builder().title("Diff yazı tipi").build(),
    ));
    font.set_level(gtk4::FontLevel::Family);
    font.set_font_desc(&gtk4::pango::FontDescription::from_string(
        &cfg.ui.diff_font,
    ));
    let c2 = ctx.clone();
    font.connect_font_desc_notify(move |b| {
        if let Some(fam) = b
            .font_desc()
            .and_then(|d| d.family().map(|f| f.to_string()))
        {
            save(&c2, true, |c| c.ui.diff_font = fam);
        }
    });
    row(
        &g,
        "Yazı tipi",
        Some("Diff ve dosya yolları için; eş aralıklı önerilir."),
        &font,
    );
    row(
        &g,
        "Satır numaraları",
        None,
        &switch(ctx, cfg.ui.diff_line_numbers, false, |c, v| {
            c.ui.diff_line_numbers = v
        }),
    );
    row(
        &g,
        "Uzun satırları kaydır",
        None,
        &switch(ctx, cfg.ui.diff_wrap, false, |c, v| c.ui.diff_wrap = v),
    );
    row(
        &g,
        "Yan yana görünüm",
        Some("Eski ve yeni sürüm iki sütunda; satır seçimi birleşik görünümde."),
        &switch(ctx, cfg.ui.diff_split, false, |c, v| c.ui.diff_split = v),
    );
    row(
        &g,
        "Boşluk farklarını gizle",
        Some("Açıkken hunk/satır aşamalama güvenlik için kapanır."),
        &switch(ctx, cfg.ui.diff_ignore_whitespace, false, |c, v| {
            c.ui.diff_ignore_whitespace = v
        }),
    );
    row(
        &g,
        "Sekme genişliği",
        None,
        &number(
            ctx,
            cfg.ui.diff_tab_width as f64,
            1.0,
            16.0,
            1.0,
            "boşluk",
            false,
            |c, v| c.ui.diff_tab_width = v as u32,
        ),
    );
    p.append(&g.root);
    p
}

/// Shift'in vurgu kutucukları: seçilen kalkar, tik gösterir ve altını çizer.
fn accent_swatches(ctx: &SharedCtx, current: &str) -> gtk4::Box {
    let current = if current == "logo" { "blue" } else { current };
    let swatches = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let accent_name = gtk4::Label::builder()
        .css_classes(["caption", "dim", "swatch-name"])
        .width_chars(9)
        .xalign(1.0)
        .build();
    let mut first: Option<gtk4::ToggleButton> = None;
    let mut all = vec![("system", "Masaüstü")];
    all.extend(theme::ACCENTS.iter().map(|(id, _, label)| (*id, *label)));
    for (id, label) in all {
        let cell = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(5)
            .css_classes(["swatch-cell"])
            .build();
        let b = gtk4::ToggleButton::builder()
            .css_classes(["swatch", &format!("swatch-{id}")])
            .tooltip_text(label)
            .build();
        let img = gtk4::Image::from_icon_name(if id == "system" {
            icons::COMPUTER
        } else {
            icons::CHECK
        });
        img.add_css_class(if id == "system" {
            "swatch-system-icon"
        } else {
            "swatch-check"
        });
        b.set_child(Some(&img));
        let line = gtk4::Box::builder()
            .css_classes(["swatch-line", &format!("swatch-line-{id}")])
            .build();
        cell.append(&b);
        cell.append(&line);
        if let Some(f) = &first {
            b.set_group(Some(f));
        } else {
            first = Some(b.clone());
        }
        if current == id {
            cell.add_css_class("selected");
            accent_name.set_label(label);
        }
        b.set_active(current == id);
        let (ctx, id, label, name_lbl) = (
            ctx.clone(),
            id.to_string(),
            label.to_string(),
            accent_name.clone(),
        );
        b.connect_toggled(move |b| {
            let Some(cell) = b.parent() else { return };
            if b.is_active() {
                cell.add_css_class("selected");
                name_lbl.set_label(&label);
                let id = id.clone();
                save(&ctx, true, move |c| c.ui.accent = id);
            } else {
                cell.remove_css_class("selected");
            }
        });
        swatches.append(&cell);
    }
    let accent_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    accent_box.append(&accent_name);
    accent_box.append(&swatches);
    accent_box
}

fn behaviour_page(ctx: &SharedCtx) -> gtk4::Box {
    let cfg = ctx.cfg.borrow().clone();
    let p = page();
    let g = group("BAŞLANGIÇ VE YENİLEME");
    row(
        &g,
        "Açılışta son depoyu aç",
        None,
        &switch(ctx, cfg.ui.open_last_repo, false, |c, v| {
            c.ui.open_last_repo = v
        }),
    );
    row(
        &g,
        "Pencere odaklanınca yenile",
        Some("Başka bir araçta yapılan değişiklikleri yakalar."),
        &switch(ctx, cfg.ui.refresh_on_focus, false, |c, v| {
            c.ui.refresh_on_focus = v
        }),
    );
    let mins = [0u32, 5, 15, 30, 60];
    row(
        &g,
        "Otomatik getirme",
        Some("Uzaktaki değişiklikleri arka planda sessizce indirir."),
        &seg(
            ctx,
            &["Kapalı", "5 dk", "15 dk", "30 dk", "60 dk"],
            pos(&mins, &cfg.ui.auto_fetch_minutes, 0),
            false,
            move |c, i| c.ui.auto_fetch_minutes = mins[i],
        ),
    );
    p.append(&g.root);
    let g = group("BİLDİRİMLER VE LİSTE");
    row(
        &g,
        "Masaüstü bildirimleri",
        Some("Pencere arka plandayken push tamamlanınca ya da yeni commit gelince."),
        &switch(ctx, cfg.ui.notifications, false, |c, v| {
            c.ui.notifications = v
        }),
    );
    row(
        &g,
        "Değişiklikleri klasör ağacında göster",
        Some("Kapalıyken düz liste."),
        &switch(ctx, cfg.ui.changes_tree, false, |c, v| {
            c.ui.changes_tree = v
        }),
    );
    p.append(&g.root);
    p
}

fn git_page(ctx: &SharedCtx) -> gtk4::Box {
    let cfg = ctx.cfg.borrow().clone();
    let p = page();
    let g = group("KİMLİK");
    row(
        &g,
        "Ad",
        Some("Depoda user.name yoksa commit imzası için."),
        &text_field(
            ctx,
            cfg.git.user_name.as_deref().unwrap_or(""),
            "depodaki user.name",
            |c, v| c.git.user_name = opt(v),
        ),
    );
    row(
        &g,
        "E-posta",
        Some("Depoda user.email yoksa."),
        &text_field(
            ctx,
            cfg.git.user_email.as_deref().unwrap_or(""),
            "depodaki user.email",
            |c, v| c.git.user_email = opt(v),
        ),
    );
    p.append(&g.root);
    let g = group("DALLAR VE SENKRONİZASYON");
    row(
        &g,
        "Varsayılan dal adı",
        Some("Yeni yerel depolarda."),
        &text_field(ctx, &cfg.git.default_branch, "main", |c, v| {
            c.git.default_branch = if v.is_empty() { "main".into() } else { v }
        }),
    );
    row(
        &g,
        "Pull stratejisi",
        Some("Yalnız fast-forward: dallar ayrışmışsa birleştirme yapmaz."),
        &seg(
            ctx,
            &["Birleştir", "Yalnız fast-forward"],
            usize::from(cfg.git.pull_strategy == "ff-only"),
            false,
            |c, i| c.git.pull_strategy = ["merge", "ff-only"][i].into(),
        ),
    );
    row(
        &g,
        "Birleştirmede her zaman merge commit'i",
        Some("--no-ff varsayılanı."),
        &switch(ctx, cfg.git.no_ff_default, false, |c, v| {
            c.git.no_ff_default = v
        }),
    );
    row(
        &g,
        "Güvenli zorla itme",
        Some(
            "Uzaktaki dal siz son getirdiğinizden beri değiştiyse zorla itmeyi durdurur (force-with-lease).",
        ),
        &switch(ctx, cfg.git.force_with_lease, false, |c, v| {
            c.git.force_with_lease = v
        }),
    );
    p.append(&g.root);
    let g = group("COMMIT");
    row(
        &g,
        "Özet satırı uyarı sınırı",
        Some("0 = kapalı."),
        &number(
            ctx,
            cfg.git.summary_limit as f64,
            0.0,
            200.0,
            1.0,
            "karakter",
            false,
            |c, v| c.git.summary_limit = v as usize,
        ),
    );
    let tpl = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .left_margin(8)
        .right_margin(8)
        .build();
    tpl.buffer().set_text(&cfg.git.commit_template);
    let (c2, t2) = (ctx.clone(), tpl.clone());
    tpl.buffer().connect_changed(move |_| {
        let t = text_of(&t2);
        c2.update_cfg(|c| c.git.commit_template = t);
    });
    let sc = gtk4::ScrolledWindow::builder()
        .child(&tpl)
        .min_content_height(80)
        .min_content_width(260)
        .build();
    sc.add_css_class("frame");
    row(
        &g,
        "Commit şablonu",
        Some("Boş commit kutusuna konur."),
        &sc,
    );
    p.append(&g.root);
    p
}

fn github_page(ctx: &SharedCtx, win: &gtk4::Window) -> gtk4::Box {
    let cfg = ctx.cfg.borrow().clone();
    let p = page();
    let g = group("HESAP");
    let status = match (&cfg.github.username, branch_core::github::auth::has_token()) {
        (Some(u), true) => format!("Giriş yapıldı: {u}"),
        (_, true) => "Token kayıtlı".into(),
        _ => "Giriş yapılmadı".into(),
    };
    let manage = icons::button(icons::GITHUB, "Hesabı yönet…");
    let (c2, w2) = (ctx.clone(), win.clone());
    manage.connect_clicked(move |_| {
        w2.close();
        crate::ui::github::account_dialog(&c2);
    });
    row(
        &g,
        &status,
        Some("Token sistem anahtarlığında saklanır."),
        &manage,
    );
    p.append(&g.root);
    let g = group("SUNUCU");
    row(
        &g,
        "API adresi",
        Some("GitHub Enterprise için değiştirin."),
        &text_field(
            ctx,
            &cfg.github.api_base,
            "https://api.github.com",
            |c, v| {
                c.github.api_base = if v.is_empty() {
                    "https://api.github.com".into()
                } else {
                    v
                }
            },
        ),
    );
    row(
        &g,
        "Web adresi",
        None,
        &text_field(ctx, &cfg.github.web_base, "https://github.com", |c, v| {
            c.github.web_base = if v.is_empty() {
                "https://github.com".into()
            } else {
                v
            }
        }),
    );
    row(
        &g,
        "OAuth Client ID",
        Some("İsteğe bağlı — kendi OAuth uygulamanızın kimliği; boşsa yalnız token ile giriş."),
        &text_field(
            ctx,
            cfg.github.device_client_id.as_deref().unwrap_or(""),
            "isteğe bağlı",
            |c, v| c.github.device_client_id = opt(v),
        ),
    );
    p.append(&g.root);
    let g = group("VARSAYILANLAR");
    row(
        &g,
        "Yeni depolar özel olsun",
        Some("Yayınla penceresinin başlangıç değeri."),
        &switch(ctx, cfg.github.default_private, false, |c, v| {
            c.github.default_private = v
        }),
    );
    row(
        &g,
        "Pull Request'leri taslak aç",
        None,
        &switch(ctx, cfg.github.pr_draft_default, false, |c, v| {
            c.github.pr_draft_default = v
        }),
    );
    p.append(&g.root);
    p
}

fn advanced_page(ctx: &SharedCtx, win: &gtk4::Window) -> gtk4::Box {
    let cfg = ctx.cfg.borrow().clone();
    let p = page();
    let g = group("PERFORMANS");
    let modes = ["auto", "on", "off"];
    row(
        &g,
        "Dosya izleyici",
        Some("Otomatik: çok büyük depolarda yalnız .git izlenir."),
        &seg(
            ctx,
            &["Otomatik", "Her zaman", "Kapalı"],
            pos(&modes, &cfg.ui.watcher.as_str(), 0),
            false,
            move |c, i| c.ui.watcher = modes[i].into(),
        ),
    );
    row(
        &g,
        "İzlenecek en fazla klasör",
        Some("Aşılırsa çalışma dizini izlenmez."),
        &number(
            ctx,
            cfg.ui.watch_dir_limit as f64,
            500.0,
            100_000.0,
            500.0,
            "klasör",
            false,
            |c, v| c.ui.watch_dir_limit = v as usize,
        ),
    );
    row(
        &g,
        "Satır sayımı sınırı",
        Some("Bu sayıdan çok değişiklikte +/− sayıları hesaplanmaz."),
        &number(
            ctx,
            cfg.ui.count_limit as f64,
            100.0,
            50_000.0,
            100.0,
            "dosya",
            false,
            |c, v| c.ui.count_limit = v as usize,
        ),
    );
    row(
        &g,
        "Büyük diff eşiği",
        Some("Üstündeki diff'ler önce özet olarak gösterilir."),
        &number(
            ctx,
            cfg.ui.big_diff_lines as f64,
            500.0,
            200_000.0,
            500.0,
            "satır",
            false,
            |c, v| c.ui.big_diff_lines = v as usize,
        ),
    );
    p.append(&g.root);

    let g = group("VERİLER");
    let clear = icons::button(icons::DELETE, "Temizle…");
    clear.add_css_class("danger");
    let (c2, w2) = (ctx.clone(), win.clone());
    clear.connect_clicked(move |_| {
        let Some(Ok(repo)) = c2.repo() else {
            return c2.say("önce bir depo seçin");
        };
        let path = branch_core::undo::journal_path(&repo);
        let c3 = c2.clone();
        dialogs::confirm_destructive(
            Some(&w2),
            "İşlem geçmişini temizle",
            "Bu deponun geri alma günlüğü silinecek; önceki işlemler artık geri alınamaz.",
            "Temizle",
            move || {
                let _ = std::fs::remove_file(&path);
                c3.say("işlem geçmişi temizlendi");
            },
        );
    });
    row(
        &g,
        "Bu deponun işlem geçmişi",
        Some("Geri alma günlüğünü siler."),
        &clear,
    );
    let open_dir = |label: &str, dir: std::path::PathBuf| {
        let b = icons::button(icons::FOLDER, label);
        let w = win.clone();
        b.connect_clicked(move |_| {
            let _ = std::fs::create_dir_all(&dir);
            crate::ui::app::open_url(Some(&w), &gtk4::gio::File::for_path(&dir).uri());
        });
        b
    };
    row(
        &g,
        "Yapılandırma",
        Some("config.toml"),
        &open_dir("Klasörü aç", AppConfig::config_dir()),
    );
    row(
        &g,
        "Çökme günlüğü",
        Some("Beklenmedik kapanmalarda crash.log buraya yazılır."),
        &open_dir("Klasörü aç", branch_core::config::state_dir()),
    );
    p.append(&g.root);
    p
}

fn diagnostics() -> String {
    let os = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("PRETTY_NAME=")
                    .map(|v| v.trim_matches('"').to_string())
            })
        })
        .unwrap_or_else(|| "Linux".into());
    let lg = git2::Version::get().libgit2_version();
    format!(
        "Branch {}\nGTK {}.{}.{}\nlibgit2 {}.{}.{}\nSistem: {os}\nMasaüstü: {}\nOturum: {}",
        env!("CARGO_PKG_VERSION"),
        gtk4::major_version(),
        gtk4::minor_version(),
        gtk4::micro_version(),
        lg.0,
        lg.1,
        lg.2,
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "?".into()),
        std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "?".into()),
    )
}

fn about_page(win: &gtk4::Window) -> gtk4::Box {
    let p = page();
    let hero = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    hero.set_halign(gtk4::Align::Center);
    let logo = gtk4::Image::from_icon_name(branch_core::config::APP_ID);
    logo.set_pixel_size(96);
    logo.add_css_class("about-logo");
    hero.append(&logo);
    hero.append(
        &gtk4::Label::builder()
            .label("Branch")
            .css_classes(["title-1"])
            .build(),
    );
    hero.append(
        &gtk4::Label::builder()
            .label(format!("Sürüm {}", env!("CARGO_PKG_VERSION")))
            .css_classes(["dim"])
            .build(),
    );
    hero.append(
        &gtk4::Label::builder()
            .label("Linux için Git ve GitHub istemcisi")
            .css_classes(["dim"])
            .build(),
    );
    p.append(&hero);

    let g = group("SİSTEM");
    let diag = diagnostics();
    let copy = icons::button(icons::COPY, "Kopyala");
    let (w, d) = (win.clone(), diag.clone());
    copy.connect_clicked(move |_| w.clipboard().set_text(&d));
    let lbl = gtk4::Label::builder()
        .label(&diag)
        .xalign(0.0)
        .selectable(true)
        .hexpand(true)
        .css_classes(["mono", "caption"])
        .build();
    let r = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(16)
        .css_classes(["pref-row"])
        .build();
    r.append(&lbl);
    copy.set_valign(gtk4::Align::Center);
    r.append(&copy);
    g.list.append(&r);
    p.append(&g.root);

    let g = group("BAĞLANTILAR");
    for (title, sub, url) in [
        (
            "Proje sayfası",
            "Kaynak kod ve sürümler",
            "https://github.com/ensignalp/branch",
        ),
        (
            "Sorun bildir",
            "Hata ve önerileriniz için",
            "https://github.com/ensignalp/branch/issues",
        ),
    ] {
        let b = icons::button(icons::EXTERNAL, "Aç");
        let w = win.clone();
        b.connect_clicked(move |_| crate::ui::app::open_url(Some(&w), url));
        row(&g, title, Some(sub), &b);
    }
    p.append(&g.root);
    p.append(
        &gtk4::Label::builder()
            .label("© Ensignsoft · MIT lisansı · İkonlar: Phosphor Icons (MIT)")
            .css_classes(["caption", "dim"])
            .halign(gtk4::Align::Center)
            .build(),
    );
    p
}
