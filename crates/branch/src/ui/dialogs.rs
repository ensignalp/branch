//! Diyaloglar: onay, hata, metin girişi, çakışma çözümü, geri alma, stash, ayarlar.
//!
//! GTK4'te `Dialog::run` yoktur; tüm diyaloglar geri çağırma tabanlıdır.
//! `Dialog`/`FileChooserDialog` GTK 4.10'dan beri deprecated ama davranış
//! olarak stabil ve GTK 4.x boyunca korunuyor; bilinçli kullanım.

use crate::ui::app::{AppEvent, SharedCtx, UiError, rel_time, set_margins, text_of};
use branch_core::ErrorKind;
use branch_core::merge::{
    ResolveChoice, abort as merge_abort, commit_merge, conflicts, resolve, resolve_custom,
};
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, Dialog, Entry, Label, ListBox, ListBoxRow, Orientation, ResponseType,
    ScrolledWindow, TextView, Window,
};
use std::cell::RefCell;
use std::rc::Rc;

/// Ortak diyalog iskeleti.
pub fn base_dialog(parent: Option<&impl IsA<Window>>, title: &str, w: i32, h: i32) -> Dialog {
    let dlg = Dialog::builder()
        .title(title)
        .modal(true)
        .default_width(w)
        .build();
    // Varsayılan yükseklik yerine içerik alt sınırı: içerik büyükse pencere
    // büyür (GTK'nın "needs at least" ölçüm uyarısı seli böyle önlenir).
    if h > 0 {
        dlg.content_area().set_size_request(-1, (h - 140).max(120));
    }
    if let Some(p) = parent {
        dlg.set_transient_for(Some(p));
    }
    dlg.add_css_class("branch-dialog");
    set_margins(&dlg.content_area(), 16);
    dlg.content_area().set_spacing(8);
    dlg
}

fn once<F>(f: F) -> Rc<RefCell<Option<F>>> {
    Rc::new(RefCell::new(Some(f)))
}

/// Onay diyaloğu; `on_ok` yalnız onayda çağrılır.
pub fn confirm<F: FnOnce() + 'static>(
    parent: Option<&impl IsA<Window>>,
    title: &str,
    text: &str,
    on_ok: F,
) {
    confirm_with(parent, title, text, "Tamam", false, on_ok)
}

/// Yıkıcı işlem onayı: kırmızı, açıkça adlandırılmış düğme.
pub fn confirm_destructive<F: FnOnce() + 'static>(
    parent: Option<&impl IsA<Window>>,
    title: &str,
    text: &str,
    action: &str,
    on_ok: F,
) {
    confirm_with(parent, title, text, action, true, on_ok)
}

fn confirm_with<F: FnOnce() + 'static>(
    parent: Option<&impl IsA<Window>>,
    title: &str,
    text: &str,
    action: &str,
    destructive: bool,
    on_ok: F,
) {
    // Shift'in kart mesaj diyaloğu (başlıksız, ikon karolu).
    let parent = parent.map(|p| p.upcast_ref::<Window>().clone());
    let on_ok = once(on_ok);
    let (tone, class) = if destructive {
        (crate::ui::widgets::Tone::Danger, "danger-solid")
    } else {
        (crate::ui::widgets::Tone::Info, "accent")
    };
    crate::ui::widgets::message(
        parent.as_ref(),
        tone,
        title,
        text,
        &[("Vazgeç", "soft"), (action, class)],
        if destructive { 0 } else { 1 },
        Some(0),
        move |i| {
            if i == 1
                && let Some(cb) = on_ok.borrow_mut().take()
            {
                cb();
            }
        },
    );
}

/// Tek satırlık metin girişi; `on_ok(value)` boş olmayan değerle çağrılır.
pub fn input<F: FnOnce(String) + 'static>(
    parent: Option<&impl IsA<Window>>,
    title: &str,
    placeholder: &str,
    initial: Option<&str>,
    on_ok: F,
) {
    input_opt(parent, title, placeholder, initial, false, on_ok)
}

/// `allow_empty` ise boş değer de kabul edilir.
pub fn input_opt<F: FnOnce(String) + 'static>(
    parent: Option<&impl IsA<Window>>,
    title: &str,
    placeholder: &str,
    initial: Option<&str>,
    allow_empty: bool,
    on_ok: F,
) {
    let dlg = base_dialog(parent, title, 380, 0);
    let entry = Entry::builder()
        .placeholder_text(placeholder)
        .text(initial.unwrap_or(""))
        .activates_default(true)
        .build();
    dlg.content_area().append(&entry);
    dlg.add_button("Vazgeç", ResponseType::Cancel);
    dlg.add_button("Tamam", ResponseType::Ok)
        .add_css_class("suggested-action");
    dlg.set_default_response(ResponseType::Ok);
    let on_ok = once(on_ok);
    dlg.connect_response(move |dlg, resp| {
        if resp == ResponseType::Ok {
            let value = entry.text().trim().to_string();
            if value.is_empty() && !allow_empty {
                entry.add_css_class("error");
                return; // boş girdi: pencereyi açık tut
            }
            if let Some(cb) = on_ok.borrow_mut().take() {
                cb(value);
            }
        }
        dlg.close();
    });
    dlg.present();
}

/// Çok satırlı metin girişi (özel çakışma çözümü).
pub fn multiline<F: FnOnce(String) + 'static>(
    parent: Option<&impl IsA<Window>>,
    title: &str,
    initial: &str,
    on_ok: F,
) {
    let dlg = base_dialog(parent, title, 720, 520);
    let view = TextView::builder()
        .monospace(true)
        .wrap_mode(gtk4::WrapMode::None)
        .top_margin(6)
        .bottom_margin(6)
        .left_margin(6)
        .right_margin(6)
        .build();
    view.buffer().set_text(initial);
    let scroll = ScrolledWindow::builder()
        .child(&view)
        .hexpand(true)
        .vexpand(true)
        .build();
    scroll.add_css_class("frame");
    dlg.content_area().append(
        &Label::builder()
            .label("Çakışma işaretlerini (<<<<<<<, =======, >>>>>>>) kaldırıp son hâli düzenleyin.")
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build(),
    );
    dlg.content_area().append(&scroll);
    dlg.add_button("Vazgeç", ResponseType::Cancel);
    dlg.add_button("Kaydet ve çözüldü işaretle", ResponseType::Ok)
        .add_css_class("suggested-action");
    let on_ok = once(on_ok);
    dlg.connect_response(move |dlg, resp| {
        if resp == ResponseType::Ok
            && let Some(cb) = on_ok.borrow_mut().take()
        {
            cb(text_of(&view));
        }
        dlg.close();
    });
    dlg.present();
}

/// Klasör seçtirip `on_ok(path)` çağırır.
pub fn choose_folder<F: FnOnce(String) + 'static>(
    parent: Option<&impl IsA<Window>>,
    title: &str,
    on_ok: F,
) {
    choose_folder_at(parent, title, None, on_ok)
}

/// Masaüstü portalı (GNOME'da Nautilus) ile klasör seçimi; `start` başlangıç klasörü.
pub fn choose_folder_at<F: FnOnce(String) + 'static>(
    parent: Option<&impl IsA<Window>>,
    title: &str,
    start: Option<&str>,
    on_ok: F,
) {
    let parent = parent.map(|p| p.upcast_ref::<Window>().clone());
    let home = std::env::var("HOME").ok();
    crate::ui::portal::choose_folder(parent.as_ref(), title, start.or(home.as_deref()), on_ok);
}

/// Hata türüne göre açıklama.
pub fn error_hint(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::Auth => {
            "GitHub oturumu yok ya da süresi dolmuş. Hesap penceresinden yeniden giriş yapın. SSH adresleri için anahtarınızın ssh-agent'a ekli olduğundan emin olun."
        }
        ErrorKind::Conflict => "Değişiklikler çakıştı; çözüm aracını kullanın.",
        ErrorKind::Network => {
            "Ağ bağlantısı kurulamadı. Bağlantınızı kontrol edip yeniden deneyin."
        }
        ErrorKind::Permission => {
            "İşlem reddedildi. Depo erişiminizi, token kapsamlarını (repo) ya da uzak dalın güncelliğini kontrol edin."
        }
        ErrorKind::NotRepository => "Seçilen klasör bir git deposu değil.",
        ErrorKind::Other => "",
    }
}

fn error_title(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::Auth => "Kimlik doğrulama gerekli",
        ErrorKind::Conflict => "Birleştirme çakışması",
        ErrorKind::Network => "Ağ hatası",
        ErrorKind::Permission => "Yetki / ret hatası",
        ErrorKind::NotRepository => "Git deposu değil",
        ErrorKind::Other => "İşlem başarısız",
    }
}

/// Basit hata diyaloğu (türsüz).
pub fn error_dialog(parent: Option<&impl IsA<Window>>, msg: &str, hint: &str) {
    error_dialog_full(
        None,
        parent,
        &UiError {
            msg: msg.into(),
            kind: ErrorKind::Other,
        },
        hint,
        None,
    );
}

/// Hata diyaloğu: türe göre başlık, açıklama ve çözüm düğmeleri.
/// - Auth → "Giriş yap" (Hesap penceresi)
/// - Network → "Yeniden dene" (`retry` verilmişse)
/// - Conflict → "Çakışmaları çöz"
pub fn show_error(ctx: &SharedCtx, err: &UiError, retry: Option<Rc<dyn Fn()>>) {
    error_dialog_full(
        Some(ctx),
        ctx.parent().as_ref(),
        err,
        error_hint(err.kind),
        retry,
    );
}

fn error_dialog_full(
    ctx: Option<&SharedCtx>,
    parent: Option<&impl IsA<Window>>,
    err: &UiError,
    hint: &str,
    retry: Option<Rc<dyn Fn()>>,
) {
    // Shift'in hata iletisi: türe göre çözüm düğmeleri, en sağda birincil.
    #[derive(Clone, Copy)]
    enum Act {
        Close,
        Copy,
        Retry,
        Login,
        Resolve,
    }
    let mut acts: Vec<(&str, &str, Act)> = vec![("Kopyala", "soft", Act::Copy)];
    if ctx.is_some()
        && retry.is_some()
        && matches!(
            err.kind,
            ErrorKind::Network | ErrorKind::Auth | ErrorKind::Other
        )
    {
        acts.push(("Yeniden dene", "soft", Act::Retry));
    }
    match (ctx.is_some(), err.kind) {
        (true, ErrorKind::Auth) => acts.push(("Giriş yap…", "accent", Act::Login)),
        (true, ErrorKind::Conflict) => acts.push(("Çakışmaları çöz…", "accent", Act::Resolve)),
        _ => acts.push(("Tamam", "accent", Act::Close)),
    }
    let close_idx = acts.len() - 1;
    let body = if hint.is_empty() {
        err.msg.clone()
    } else {
        format!("{}\n\n{hint}", err.msg)
    };
    let buttons: Vec<(&str, &str)> = acts.iter().map(|(l, c, _)| (*l, *c)).collect();
    let parent = parent.map(|p| p.upcast_ref::<Window>().clone());
    let ctx = ctx.cloned();
    let msg = err.msg.clone();
    let clip_from = parent.clone();
    crate::ui::widgets::message(
        parent.as_ref(),
        crate::ui::widgets::Tone::Error,
        error_title(err.kind),
        &body,
        &buttons,
        close_idx,
        None,
        move |i| match acts[i].2 {
            Act::Copy => {
                if let Some(w) = &clip_from {
                    w.clipboard().set_text(&msg);
                }
            }
            Act::Retry => {
                if let Some(r) = &retry {
                    r();
                }
            }
            Act::Login => {
                if let Some(c) = &ctx {
                    crate::ui::github::account_dialog(c);
                }
            }
            Act::Resolve => {
                if let Some(c) = &ctx {
                    conflict_resolver(c);
                }
            }
            Act::Close => {}
        },
    );
}

/// Çakışma çözüm aracı: dosya başına Bizim/Onların/İkisi/Elle düzenle +
/// "Birleştirmeyi tamamla" / "İşlemi iptal et".
pub fn conflict_resolver(ctx: &SharedCtx) {
    let parent = ctx.parent();
    let repo = match ctx.repo_or_err() {
        Ok(r) => r,
        Err(e) => return show_error(ctx, &e.into(), None),
    };
    let files = match conflicts(&repo) {
        Ok(f) => f,
        Err(e) => return show_error(ctx, &e.into(), None),
    };
    if files.is_empty() {
        ctx.emit(AppEvent::Message {
            text: "çakışma kalmadı — birleştirmeyi Değişiklikler sekmesinden tamamlayın".into(),
            refresh: true,
        });
        return;
    }

    let dlg = base_dialog(parent.as_ref(), "Çakışmaları çöz", 720, 560);
    let content = dlg.content_area();
    content.append(&Label::builder()
        .label("Her dosya için hangi tarafın korunacağını seçin. \"Bizim\" = bulunduğunuz dal, \"Onların\" = birleştirilen dal.")
        .wrap(true)
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build());

    let rows_box = GtkBox::new(Orientation::Vertical, 10);
    let scroll = ScrolledWindow::builder()
        .child(&rows_box)
        .hexpand(true)
        .vexpand(true)
        .build();
    content.append(&scroll);

    let remaining = Rc::new(std::cell::Cell::new(files.len()));
    let finish = Button::builder()
        .label("Tamamla")
        .tooltip_text("Birleştirmeyi / cherry-pick'i tamamla ya da rebase'e devam et")
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();

    for f in &files {
        let card = GtkBox::new(Orientation::Vertical, 4);
        card.add_css_class("card-box");
        let title = Label::builder()
            .label(&f.path)
            .ellipsize(gtk4::pango::EllipsizeMode::Middle)
            .xalign(0.0)
            .css_classes(["conflict-path"])
            .build();
        card.append(&title);
        let side_info = format!(
            "bizim: {} · onların: {} · ortak ata: {}",
            f.ours
                .as_ref()
                .map(|s| format!("{} satır", s.lines().count()))
                .unwrap_or_else(|| "silinmiş".into()),
            f.theirs
                .as_ref()
                .map(|s| format!("{} satır", s.lines().count()))
                .unwrap_or_else(|| "silinmiş".into()),
            if f.base.is_some() { "var" } else { "yok" },
        );
        card.append(
            &Label::builder()
                .label(side_info)
                .xalign(0.0)
                .css_classes(["dim-label"])
                .build(),
        );

        let btns = GtkBox::new(Orientation::Horizontal, 6);
        let status = Label::builder().label("").hexpand(true).xalign(1.0).build();

        let mark_done: Rc<dyn Fn()> = {
            let btns = btns.clone();
            let status = status.clone();
            let remaining = remaining.clone();
            let finish = finish.clone();
            Rc::new(move || {
                btns.set_sensitive(false);
                status.set_label("✓ çözüldü");
                status.add_css_class("success");
                remaining.set(remaining.get().saturating_sub(1));
                finish.set_sensitive(remaining.get() == 0);
            })
        };

        for (label, choice) in [
            ("Bizimkini al", ResolveChoice::Ours),
            ("Onlarınkini al", ResolveChoice::Theirs),
            ("İkisini birleştir", ResolveChoice::Both),
        ] {
            let btn = Button::with_label(label);
            let ctx = ctx.clone();
            let path = f.path.clone();
            let mark_done = mark_done.clone();
            btn.connect_clicked(move |_| {
                let repo = ctx.repo_or_err();
                let path = path.clone();
                let mark_done = mark_done.clone();
                let ctx2 = ctx.clone();
                ctx.run_bg(
                    move || {
                        repo.and_then(|r| resolve(&r, &path, choice))
                            .map_err(UiError::from)
                    },
                    move |r| match r {
                        Ok(()) => mark_done(),
                        Err(e) => show_error(&ctx2, &e, None),
                    },
                );
            });
            btns.append(&btn);
        }

        // Elle düzenle: çalışma dizinindeki (işaretli) içerikle editör aç.
        let custom = Button::with_label("Elle düzenle…");
        {
            let ctx = ctx.clone();
            let path = f.path.clone();
            let dlg = dlg.clone();
            let workdir = repo.workdir().map(|w| w.join(&f.path));
            custom.connect_clicked(move |_| {
                let initial = workdir
                    .as_ref()
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .unwrap_or_default();
                let ctx = ctx.clone();
                let path = path.clone();
                let mark_done = mark_done.clone();
                multiline(
                    Some(&dlg),
                    &format!("Elle çöz: {path}"),
                    &initial,
                    move |content| {
                        let r = ctx
                            .repo_or_err()
                            .and_then(|repo| resolve_custom(&repo, &path, content.as_bytes()));
                        match r {
                            Ok(()) => mark_done(),
                            Err(e) => show_error(&ctx, &e.into(), None),
                        }
                    },
                );
            });
        }
        btns.append(&custom);
        btns.append(&status);
        card.append(&btns);
        rows_box.append(&card);
    }

    // Alt bar: mesaj + tamamla/iptal.
    let msg_view = TextView::builder()
        .height_request(60)
        .wrap_mode(gtk4::WrapMode::WordChar)
        .build();
    if let Ok(m) = std::fs::read_to_string(repo.path().join("MERGE_MSG")) {
        msg_view.buffer().set_text(m.trim());
    }
    content.append(
        &Label::builder()
            .label("Birleştirme mesajı")
            .xalign(0.0)
            .css_classes(["section-title"])
            .build(),
    );
    let msg_frame = ScrolledWindow::builder()
        .child(&msg_view)
        .min_content_height(60)
        .build();
    msg_frame.add_css_class("frame");
    content.append(&msg_frame);

    let actions = GtkBox::new(Orientation::Horizontal, 6);
    actions.set_halign(gtk4::Align::End);
    let abort_btn = Button::builder()
        .label("İşlemi iptal et")
        .css_classes(["destructive-action"])
        .build();
    {
        let ctx = ctx.clone();
        let dlg = dlg.clone();
        abort_btn.connect_clicked(move |_| {
            let ctx = ctx.clone();
            let dlg2 = dlg.clone();
            confirm_destructive(
                Some(&dlg),
                "İşlemi iptal et",
                "Birleştirme iptal edilecek ve çalışma dizini birleştirme öncesine döndürülecek. Bu sırada yaptığınız çözümler kaybolur.",
                "İptal et",
                move || {
                    let repo = ctx.repo_or_err();
                    ctx.spawn(move || AppEvent::op_event("birleştirme iptali", repo.and_then(|r| merge_abort(&r))));
                    dlg2.close();
                },
            );
        });
    }
    {
        let ctx = ctx.clone();
        let dlg = dlg.clone();
        finish.connect_clicked(move |_| {
            let msg = text_of(&msg_view).trim().to_string();
            let repo = ctx.repo_or_err();
            let cfg = ctx.cfg.borrow().clone();
            ctx.spawn(move || {
                let r = repo.and_then(|repo| {
                    commit_merge(&repo, &cfg, if msg.is_empty() { None } else { Some(&msg) })
                        .map(|_| ())
                });
                AppEvent::op_event("birleştirme", r)
            });
            dlg.close();
        });
    }
    let close = Button::with_label("Sonra");
    {
        let dlg = dlg.clone();
        let ctx = ctx.clone();
        close.connect_clicked(move |_| {
            dlg.close();
            ctx.emit(AppEvent::RefreshAll);
        });
    }
    actions.append(&abort_btn);
    actions.append(&close);
    actions.append(&finish);
    content.append(&actions);
    dlg.present();
}

/// Geri alma günlüğü diyaloğu (GitButler tarzı işlem geçmişi).
pub fn undo_dialog(ctx: &SharedCtx) {
    let parent = ctx.parent();
    let repo = match ctx.repo_or_err() {
        Ok(r) => r,
        Err(e) => return show_error(ctx, &e.into(), None),
    };
    let ops = branch_core::undo::list(&repo, 100);

    let dlg = base_dialog(parent.as_ref(), "İşlem geçmişi ve geri alma", 560, 460);
    dlg.content_area().append(&Label::builder()
        .label("Uygulama içinden yapılan işlemler kaydedilir. Seçili işlemi geri almak depoyu o işlem öncesine döndürür. Push gibi uzak işlemler geri alınamaz; onlar için Revert kullanın.")
        .wrap(true)
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build());

    let list = ListBox::builder()
        .selection_mode(gtk4::SelectionMode::Single)
        .build();
    list.add_css_class("boxed-list");
    if ops.is_empty() {
        list.append(&crate::ui::app::placeholder_label(
            "Henüz kayıtlı işlem yok",
        ));
    }
    for op in &ops {
        let row = GtkBox::new(Orientation::Horizontal, 8);
        set_margins(&row, 6);
        let col = GtkBox::new(Orientation::Vertical, 2);
        col.set_hexpand(true);
        col.append(
            &Label::builder()
                .label(format!("{} — {}", kind_label(op.kind), op.summary))
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build(),
        );
        col.append(
            &Label::builder()
                .label(rel_time(op.ts))
                .xalign(0.0)
                .css_classes(["dim-label"])
                .build(),
        );
        row.append(&col);
        if op.undo.is_none() {
            row.append(
                &Label::builder()
                    .label("geri alınamaz")
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
        let lrow = ListBoxRow::new();
        lrow.set_child(Some(&row));
        lrow.set_sensitive(op.undo.is_some());
        list.append(&lrow);
    }
    let scroll = ScrolledWindow::builder().child(&list).vexpand(true).build();
    dlg.content_area().append(&scroll);

    dlg.add_button("Kapat", ResponseType::Close);
    let undo_btn = dlg.add_button("Seçili işlemi geri al", ResponseType::Ok);
    undo_btn.add_css_class("suggested-action");
    let ctx2 = ctx.clone();
    dlg.connect_response(move |dlg, resp| {
        if resp == ResponseType::Ok {
            let Some(sel) = list.selected_row() else {
                return;
            };
            let Some(op) = ops.get(sel.index() as usize) else {
                return;
            };
            let id = op.id;
            let repo = ctx2.repo_or_err();
            ctx2.spawn(
                move || match repo.and_then(|repo| branch_core::undo::undo(&repo, id)) {
                    Ok(msg) => AppEvent::Message {
                        text: format!("↶ geri alındı: {msg}"),
                        refresh: true,
                    },
                    Err(e) => AppEvent::OpDone {
                        what: "geri al",
                        result: Err(e.into()),
                    },
                },
            );
        }
        dlg.close();
    });
    dlg.present();
}

fn kind_label(k: branch_core::undo::OpKind) -> &'static str {
    use branch_core::undo::OpKind::*;
    match k {
        Commit => "Commit",
        Amend => "Commit düzenleme",
        Stage => "Aşamalama",
        Unstage => "Aşamadan çıkarma",
        Discard => "Geri atma",
        StashPop => "Stash geri çıkar",
        MergeCommit => "Birleştirme",
        BranchCreate => "Dal",
        BranchDelete => "Dal silme",
        TagCreate => "Etiket",
        TagDelete => "Etiket silme",
        Revert => "Revert",
        LaneApply => "Sanal dal commit",
        Publish => "Yayınlama",
        Push => "Push",
        Pull => "Pull",
    }
}

/// Stash yönetimi diyaloğu.
pub fn stash_dialog(ctx: &SharedCtx) {
    let parent = ctx.parent();
    let mut repo = match ctx.repo_or_err() {
        Ok(r) => r,
        Err(e) => return show_error(ctx, &e.into(), None),
    };
    let stashes = branch_core::stash::list(&mut repo).unwrap_or_default();

    let dlg = base_dialog(parent.as_ref(), "Stash listesi", 880, 560);
    let list = ListBox::builder()
        .selection_mode(gtk4::SelectionMode::Single)
        .build();
    list.add_css_class("boxed-list");
    // Önizleme: seçili stash'in içerdiği değişiklikler.
    let preview = crate::ui::diff_view::DiffView::new(ctx);
    preview.show_placeholder("İçeriğini görmek için bir stash seçin");
    {
        let (ctx, preview) = (ctx.clone(), preview.clone());
        list.connect_row_selected(move |_, row| {
            let Some(row) = row else { return };
            let idx = row.index() as usize;
            let repo = ctx.repo_or_err();
            let p = preview.clone();
            p.show_placeholder("yükleniyor…");
            ctx.run_bg(
                move || {
                    repo.and_then(|mut r| branch_core::stash::files(&mut r, idx))
                        .map_err(|e| e.to_string())
                },
                move |r| match r {
                    Ok(files) => p.show_files(&files, "Bu stash boş"),
                    Err(e) => p.show_placeholder(&e),
                },
            );
        });
    }
    if stashes.is_empty() {
        list.append(&crate::ui::app::placeholder_label("Stash boş"));
    }
    for s in &stashes {
        let lbl = Label::builder()
            .label(format!("stash@{{{}}}  {}", s.index, s.message))
            .xalign(0.0)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        set_margins(&lbl, 6);
        list.append(&lbl);
    }
    let scroll = ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .width_request(300)
        .build();
    let split = gtk4::Paned::new(Orientation::Horizontal);
    split.set_shrink_start_child(false);
    split.set_start_child(Some(&scroll));
    split.set_end_child(Some(preview.widget()));
    split.set_vexpand(true);
    dlg.content_area().append(&split);

    let actions = GtkBox::new(Orientation::Horizontal, 6);
    for (label, kind) in [
        ("Uygula", "apply"),
        ("Uygula ve kaldır", "pop"),
        ("Sil…", "drop"),
    ] {
        let btn = Button::with_label(label);
        if kind == "drop" {
            btn.add_css_class("destructive-action");
        }
        let list = list.clone();
        let ctx = ctx.clone();
        let dlg = dlg.clone();
        let has = !stashes.is_empty();
        btn.set_sensitive(has);
        btn.connect_clicked(move |_| {
            let Some(sel) = list.selected_row() else {
                return;
            };
            let idx = sel.index() as usize;
            let run = {
                let ctx = ctx.clone();
                move || {
                    let repo = ctx.repo_or_err();
                    ctx.spawn(move || {
                        let r = repo.and_then(|mut repo| match kind {
                            "apply" => branch_core::stash::apply(&mut repo, idx, false).map(|_| ()),
                            "pop" => branch_core::stash::pop(&mut repo, idx, false).map(|_| ()),
                            _ => branch_core::stash::drop(&mut repo, idx),
                        });
                        AppEvent::op_event("stash", r)
                    });
                }
            };
            if kind == "drop" {
                confirm_destructive(
                    Some(&dlg),
                    "Stash'i sil",
                    &format!("stash@{{{idx}}} kalıcı olarak silinecek. Bu işlem geri alınamaz."),
                    "Kalıcı olarak sil",
                    run,
                );
            } else {
                run();
            }
            dlg.close();
        });
        actions.append(&btn);
    }
    dlg.content_area().append(&actions);
    dlg.add_button("Kapat", ResponseType::Close);
    dlg.connect_response(|dlg, _| dlg.close());
    dlg.present();
}
