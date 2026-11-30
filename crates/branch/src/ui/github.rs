//! GitHub entegrasyonu (GitHub Desktop tarzı):
//! - Hesap: Personal Access Token ya da OAuth cihaz akışı; token sistem
//!   anahtarlığında saklanır.
//! - Depo: klonla (URL ya da hesabınızdaki depolar), yeni yerel depo, tek
//!   tıkla yayınla.
//! - Issues: listele, filtrele, detay, yorum, aç/kapat, yeni issue.
//! - Pull Request: listele, detay, dosya diff'leri, yorum, inceleme,
//!   birleştirme, yeni PR.

use crate::ui::app::{
    AppEvent, SharedCtx, UiError, clear_list, open_url, placeholder_label, rel_iso, set_margins,
    text_of,
};
use crate::ui::dialogs;
use crate::ui::diff_view::DiffView;
use branch_core::github::models::{GhComment, GhCreateRepo, GhIssue, GhPull, GhRepo};
use branch_core::github::{self, Gh};
use branch_core::{AppConfig, BranchError};
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, CheckButton, DropDown, Entry, Label, ListBox, Orientation, Paned,
    ScrolledWindow, TextView,
};
use std::cell::RefCell;
use std::rc::Rc;

type BgResult<T> = Result<T, UiError>;

/// İş parçacığında: istemci + mevcut deponun `owner/repo` adı.
fn gh_target(cfg: &AppConfig, repo_path: Option<String>) -> branch_core::Result<(Gh, String)> {
    let path = repo_path.ok_or_else(|| BranchError::msg("önce bir depo seçin"))?;
    let repo = branch_core::repo::open(&path)?;
    let full = github::repos::full_name_for_repo(&repo, &cfg.github.web_base).ok_or_else(|| {
        BranchError::msg("bu deponun GitHub uzak adresi yok — önce “Yayınla” ile GitHub'a gönderin")
    })?;
    let gh = github::auth::client(cfg)?;
    Ok((gh, full))
}

fn wrap_label(text: &str) -> Label {
    Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        .selectable(true)
        .build()
}

fn scrolled_text(height: i32) -> (TextView, ScrolledWindow) {
    let view = TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .left_margin(6)
        .right_margin(6)
        .build();
    let sc = ScrolledWindow::builder()
        .child(&view)
        .min_content_height(height)
        .build();
    sc.add_css_class("frame");
    (view, sc)
}

fn comment_card(c: &GhComment) -> GtkBox {
    let b = GtkBox::new(Orientation::Vertical, 2);
    b.add_css_class("card-box");
    let who = c
        .user
        .as_ref()
        .map(|u| u.login.clone())
        .unwrap_or_else(|| "?".into());
    b.append(
        &Label::builder()
            .label(format!("{who} · {}", rel_iso(c.created_at.as_deref())))
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .build(),
    );
    b.append(&wrap_label(c.body.as_deref().unwrap_or("")));
    b
}

// ---------------------------------------------------------------------------
// Hesap
// ---------------------------------------------------------------------------

/// GitHub hesap penceresi: durum, PAT girişi, cihaz akışı, çıkış.
pub fn account_dialog(ctx: &SharedCtx) {
    let dlg = dialogs::base_dialog(ctx.parent().as_ref(), "GitHub hesabı", 500, 0);
    let c = dlg.content_area();
    let cfg = ctx.cfg.borrow().clone();
    let logged_in = github::auth::has_token();

    let status = Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-4"])
        .build();
    status.set_text(&match (&cfg.github.username, logged_in) {
        (Some(u), true) => format!("Giriş yapıldı: {u}"),
        (_, true) => "Token kayıtlı".to_string(),
        _ => "Giriş yapılmadı".to_string(),
    });
    c.append(&status);

    c.append(
        &Label::builder()
            .label("Personal Access Token")
            .xalign(0.0)
            .css_classes(["section-title"])
            .build(),
    );
    c.append(&Label::builder()
        .label("“repo” ve “read:user” kapsamlı bir token oluşturup yapıştırın. Token sistem anahtarlığında (GNOME Keyring / KWallet) saklanır, ayar dosyasına yazılmaz.")
        .wrap(true).xalign(0.0).max_width_chars(60).css_classes(["dim-label"]).build());
    let token = gtk4::PasswordEntry::builder()
        .placeholder_text("ghp_… / github_pat_…")
        .show_peek_icon(true)
        .hexpand(true)
        .build();
    let row = GtkBox::new(Orientation::Horizontal, 6);
    let create_link = crate::ui::icons::button(crate::ui::icons::EXTERNAL, "Token oluştur…");
    let save = Button::builder()
        .label("Doğrula ve kaydet")
        .css_classes(["suggested-action"])
        .build();
    row.append(&token);
    row.append(&save);
    c.append(&row);
    c.append(&create_link);
    let feedback = Label::builder()
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(60)
        .build();
    c.append(&feedback);

    {
        let web = cfg.github.web_base.clone();
        let d = dlg.clone();
        create_link.connect_clicked(move |_| {
            let url = format!(
                "{}/settings/tokens/new?scopes=repo,read:user&description=Branch",
                web.trim_end_matches('/')
            );
            open_url(Some(d.upcast_ref()), &url);
        });
    }
    {
        let (ctx, status, feedback, token) =
            (ctx.clone(), status.clone(), feedback.clone(), token.clone());
        save.connect_clicked(move |btn| {
            let t = token.text().trim().to_string();
            if t.is_empty() {
                feedback.set_text("token boş olamaz");
                return;
            }
            btn.set_sensitive(false);
            feedback.set_text("doğrulanıyor…");
            let api = ctx.cfg.borrow().github.api_base.clone();
            let (ctx2, status, feedback, btn) =
                (ctx.clone(), status.clone(), feedback.clone(), btn.clone());
            ctx.run_bg(
                move || -> BgResult<(String, bool)> {
                    let user = github::auth::validate(&api, &t)?;
                    let insecure = github::auth::save_token(&t)?;
                    Ok((user.login, insecure))
                },
                move |r| {
                    btn.set_sensitive(true);
                    match r {
                        Ok((login, insecure)) => {
                            on_login(&ctx2, &status, &feedback, login, insecure)
                        }
                        Err(e) => feedback.set_text(&format!("✗ {}", e.msg)),
                    }
                },
            );
        });
    }

    // OAuth cihaz akışı (yalnızca kullanıcı kendi client_id'sini girdiyse).
    if let Some(client_id) = cfg
        .github
        .device_client_id
        .clone()
        .filter(|s| !s.is_empty())
    {
        c.append(
            &Label::builder()
                .label("Tarayıcı ile giriş (OAuth)")
                .xalign(0.0)
                .css_classes(["section-title"])
                .build(),
        );
        let dev = Button::with_label("Tarayıcıda giriş yap…");
        let code_lbl = Label::builder()
            .xalign(0.0)
            .selectable(true)
            .css_classes(["title-2", "monospace"])
            .build();
        c.append(&dev);
        c.append(&code_lbl);
        let (ctx, status, feedback, d) =
            (ctx.clone(), status.clone(), feedback.clone(), dlg.clone());
        dev.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            let cid = client_id.clone();
            let (ctx2, status, feedback, code_lbl, d, btn) = (ctx.clone(), status.clone(), feedback.clone(), code_lbl.clone(), d.clone(), btn.clone());
            ctx.run_bg(
                move || github::device::start(&cid).map(|code| (cid, code)).map_err(UiError::from),
                move |r| match r {
                    Ok((cid, code)) => {
                        code_lbl.set_text(&code.user_code);
                        feedback.set_text("Açılan sayfaya yukarıdaki kodu girin ve erişimi onaylayın. Onay bekleniyor…");
                        d.clipboard().set_text(&code.user_code);
                        open_url(Some(d.upcast_ref()), &code.verification_uri);
                        let interval = code.interval;
                        poll_device(ctx2, cid, code, status, feedback, btn, interval);
                    }
                    Err(e) => {
                        btn.set_sensitive(true);
                        feedback.set_text(&format!("✗ {}", e.msg));
                    }
                },
            );
        });
    }

    if logged_in {
        let logout = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::SIGN_OUT,
                "Çıkış yap…",
            ))
            .css_classes(["destructive-action"])
            .halign(gtk4::Align::Start)
            .build();
        let (ctx, d) = (ctx.clone(), dlg.clone());
        logout.connect_clicked(move |_| {
            let (ctx2, d2) = (ctx.clone(), d.clone());
            dialogs::confirm_destructive(
                Some(&d),
                "Çıkış yap",
                "Kayıtlı GitHub token'ı anahtarlıktan silinecek.",
                "Çıkış yap",
                move || {
                    let _ = github::auth::delete_token();
                    {
                        let mut cfg = ctx2.cfg.borrow_mut();
                        cfg.github.username = None;
                        let _ = cfg.save();
                    }
                    ctx2.emit(AppEvent::Message {
                        text: "GitHub oturumu kapatıldı".into(),
                        refresh: true,
                    });
                    d2.close();
                },
            );
        });
        c.append(&logout);
    }

    dlg.add_button("Kapat", gtk4::ResponseType::Close);
    dlg.connect_response(|d, _| d.close());
    dlg.present();
}

fn on_login(ctx: &SharedCtx, status: &Label, feedback: &Label, login: String, insecure: bool) {
    {
        let mut cfg = ctx.cfg.borrow_mut();
        cfg.github.username = Some(login.clone());
        let _ = cfg.save();
    }
    status.set_text(&format!("Giriş yapıldı: {login}"));
    feedback.set_text(if insecure {
        "⚠ Sistem anahtarlığına erişilemedi; token ~/.config/branch/github-token dosyasına yalnız size okunur (0600) biçimde yazıldı."
    } else {
        "✓ Token doğrulandı ve sistem anahtarlığına kaydedildi."
    });
    ctx.emit(AppEvent::Message {
        text: format!("GitHub: {login} olarak giriş yapıldı"),
        refresh: true,
    });
}

fn poll_device(
    ctx: SharedCtx,
    cid: String,
    code: github::device::DeviceCode,
    status: Label,
    feedback: Label,
    btn: Button,
    interval: u64,
) {
    glib::timeout_add_seconds_local_once(interval.max(1) as u32, move || {
        // Pencere kapandıysa yoklamayı bırak.
        if btn.root().is_none() {
            return;
        }
        let (c2, cid2, code2) = (ctx.clone(), cid.clone(), code.clone());
        let api = ctx.cfg.borrow().github.api_base.clone();
        ctx.run_bg(
            move || -> BgResult<(github::device::PollResult, Option<(String, bool)>)> {
                let r = github::device::poll(&cid2, &code2)?;
                if let github::device::PollResult::Granted(t) = &r {
                    let user = github::auth::validate(&api, t)?;
                    let insecure = github::auth::save_token(t)?;
                    return Ok((r, Some((user.login, insecure))));
                }
                Ok((r, None))
            },
            move |r| {
                use github::device::PollResult::*;
                match r {
                    Ok((Granted(_), Some((login, insecure)))) => {
                        btn.set_sensitive(true);
                        on_login(&c2, &status, &feedback, login, insecure);
                    }
                    Ok((Pending { interval }, _)) | Ok((SlowDown { interval }, _)) => {
                        poll_device(c2, cid, code, status, feedback, btn, interval)
                    }
                    Ok((Expired, _)) | Ok((Granted(_), None)) => {
                        btn.set_sensitive(true);
                        feedback.set_text("Kodun süresi doldu — yeniden deneyin.");
                    }
                    Err(e) => {
                        btn.set_sensitive(true);
                        feedback.set_text(&format!("✗ {}", e.msg));
                    }
                }
            },
        );
    });
}

// ---------------------------------------------------------------------------
// Depo oluşturma / klonlama / yayınlama
// ---------------------------------------------------------------------------

fn default_projects_dir() -> String {
    dirs_home().join("Projeler").to_string_lossy().to_string()
}

fn dirs_home() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| ".".into())
}

/// Yeni yerel depo (git init) oluştur.
pub fn init_dialog(ctx: &SharedCtx) {
    let dlg = dialogs::base_dialog(ctx.parent().as_ref(), "Yeni yerel depo", 480, 0);
    let c = dlg.content_area();
    let name = Entry::builder()
        .placeholder_text("depo adı")
        .activates_default(true)
        .build();
    let parent = Entry::builder()
        .text(default_projects_dir())
        .hexpand(true)
        .build();
    let branch = Entry::builder()
        .text(&ctx.cfg.borrow().git.default_branch)
        .build();
    let pick = Button::with_label("Seç…");
    let prow = GtkBox::new(Orientation::Horizontal, 6);
    prow.append(&parent);
    prow.append(&pick);
    for (l, w) in [
        ("Ad", name.upcast_ref::<gtk4::Widget>()),
        ("Konum", prow.upcast_ref()),
        ("Varsayılan dal", branch.upcast_ref()),
    ] {
        c.append(&Label::builder().label(l).xalign(0.0).build());
        c.append(w);
    }
    {
        let (parent, d) = (parent.clone(), dlg.clone());
        pick.connect_clicked(move |_| {
            let parent = parent.clone();
            let start = parent.text().to_string();
            dialogs::choose_folder_at(Some(&d), "Konum seç", Some(&start), move |p| {
                parent.set_text(&p)
            });
        });
    }
    dlg.add_button("Vazgeç", gtk4::ResponseType::Cancel);
    dlg.add_button("Oluştur", gtk4::ResponseType::Ok)
        .add_css_class("suggested-action");
    dlg.set_default_response(gtk4::ResponseType::Ok);
    let ctx = ctx.clone();
    dlg.connect_response(move |d, resp| {
        if resp == gtk4::ResponseType::Ok {
            let n = name.text().trim().to_string();
            if n.is_empty() || n.contains('/') {
                name.add_css_class("error");
                return;
            }
            let path = std::path::Path::new(parent.text().trim()).join(&n);
            if path.join(".git").exists() {
                dialogs::error_dialog(
                    Some(d),
                    "Bu klasörde zaten bir git deposu var.",
                    "“Var olan depoyu ekle” seçeneğini kullanın.",
                );
                return;
            }
            let path = path.to_string_lossy().to_string();
            let b = branch.text().trim().to_string();
            let b = if b.is_empty() { "main".to_string() } else { b };
            match branch_core::repo::init(&path, &b) {
                Ok(_) => ctx.emit(AppEvent::OpenRepo(path)),
                Err(e) => return dialogs::show_error(&ctx, &e.into(), None),
            }
        }
        d.close();
    });
    dlg.present();
}

/// Klonla: URL ya da GitHub hesabındaki depolar listesinden.
pub fn clone_dialog(ctx: &SharedCtx) {
    let dlg = dialogs::base_dialog(ctx.parent().as_ref(), "Depo klonla", 620, 560);
    let c = dlg.content_area();

    let filter = Entry::builder()
        .placeholder_text("hesabınızdaki depolarda ara…")
        .build();
    let list = ListBox::new();
    list.add_css_class("boxed-list");
    let scroll = ScrolledWindow::builder().child(&list).vexpand(true).build();
    c.append(
        &Label::builder()
            .label("GitHub depolarınız")
            .xalign(0.0)
            .css_classes(["section-title"])
            .build(),
    );
    c.append(&filter);
    c.append(&scroll);

    let url = Entry::builder()
        .placeholder_text(
            "https://github.com/kullanici/depo.git ya da git@github.com:kullanici/depo.git",
        )
        .build();
    let dest_parent = Entry::builder()
        .text(default_projects_dir())
        .hexpand(true)
        .build();
    let pick = Button::with_label("Seç…");
    let drow = GtkBox::new(Orientation::Horizontal, 6);
    drow.append(&dest_parent);
    drow.append(&pick);
    let progress = gtk4::ProgressBar::builder()
        .show_text(true)
        .visible(false)
        .build();
    c.append(
        &Label::builder()
            .label("URL")
            .xalign(0.0)
            .css_classes(["section-title"])
            .build(),
    );
    c.append(&url);
    c.append(
        &Label::builder()
            .label("Hedef klasör (depo adıyla alt klasör oluşturulur)")
            .xalign(0.0)
            .build(),
    );
    c.append(&drow);
    c.append(&progress);

    {
        let (dp, d) = (dest_parent.clone(), dlg.clone());
        pick.connect_clicked(move |_| {
            let dp = dp.clone();
            let start = dp.text().to_string();
            dialogs::choose_folder_at(Some(&d), "Hedef klasör", Some(&start), move |p| {
                dp.set_text(&p)
            });
        });
    }

    // Depo listesi.
    let repos: Rc<RefCell<Vec<GhRepo>>> = Rc::new(RefCell::new(Vec::new()));
    let fill = {
        let (list, repos, filter) = (list.clone(), repos.clone(), filter.clone());
        Rc::new(move || {
            clear_list(&list);
            let q = filter.text().to_lowercase();
            let all = repos.borrow();
            let shown: Vec<&GhRepo> = all
                .iter()
                .filter(|r| q.is_empty() || r.full_name.to_lowercase().contains(&q))
                .collect();
            if shown.is_empty() {
                list.append(&placeholder_label(if all.is_empty() {
                    "Liste için Hesap penceresinden giriş yapın ya da URL girin"
                } else {
                    "Eşleşen depo yok"
                }));
            }
            for r in shown {
                let b = GtkBox::new(Orientation::Vertical, 1);
                set_margins(&b, 4);
                b.append(
                    &Label::builder()
                        .label(format!(
                            "{}{}",
                            r.full_name,
                            if r.private { "  🔒" } else { "" }
                        ))
                        .xalign(0.0)
                        .build(),
                );
                if let Some(d) = &r.description {
                    b.append(
                        &Label::builder()
                            .label(d)
                            .xalign(0.0)
                            .ellipsize(gtk4::pango::EllipsizeMode::End)
                            .css_classes(["dim-label", "caption"])
                            .build(),
                    );
                }
                list.append(&b);
            }
        })
    };
    {
        let fill = fill.clone();
        filter.connect_changed(move |_| fill());
    }
    {
        let (repos, filter, url) = (repos.clone(), filter.clone(), url.clone());
        list.connect_row_activated(move |_, row| {
            let q = filter.text().to_lowercase();
            let all = repos.borrow();
            let shown: Vec<&GhRepo> = all
                .iter()
                .filter(|r| q.is_empty() || r.full_name.to_lowercase().contains(&q))
                .collect();
            if let Some(r) = shown.get(row.index() as usize) {
                url.set_text(&r.clone_url);
            }
        });
    }
    fill();
    if github::auth::has_token() {
        let cfg = ctx.cfg.borrow().clone();
        let (repos, fill) = (repos.clone(), fill.clone());
        ctx.run_bg(
            move || -> BgResult<Vec<GhRepo>> {
                let gh = github::auth::client(&cfg)?;
                let mut out = Vec::new();
                for page in 1..=3 {
                    let batch = github::repos::list(&gh, page, 100)?;
                    let done = batch.len() < 100;
                    out.extend(batch);
                    if done {
                        break;
                    }
                }
                Ok(out)
            },
            move |r| {
                if let Ok(v) = r {
                    *repos.borrow_mut() = v;
                }
                fill();
            },
        );
    }

    dlg.add_button("Vazgeç", gtk4::ResponseType::Cancel);
    let clone_btn = dlg.add_button("Klonla", gtk4::ResponseType::Ok);
    clone_btn.add_css_class("suggested-action");
    let ctx = ctx.clone();
    dlg.connect_response(move |d, resp| {
        if resp != gtk4::ResponseType::Ok {
            d.close();
            return;
        }
        let u = url.text().trim().to_string();
        let name = u
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .rsplit(['/', ':'])
            .next()
            .unwrap_or("")
            .to_string();
        if u.is_empty() || name.is_empty() {
            url.add_css_class("error");
            return;
        }
        let dest = std::path::Path::new(dest_parent.text().trim()).join(&name);
        if dest.exists()
            && std::fs::read_dir(&dest)
                .map(|mut r| r.next().is_some())
                .unwrap_or(true)
        {
            dialogs::error_dialog(
                Some(d),
                &format!("{} zaten var ve boş değil.", dest.display()),
                "Başka bir hedef klasör seçin.",
            );
            return;
        }
        let dest = dest.to_string_lossy().to_string();
        if let Some(p) = std::path::Path::new(&dest).parent() {
            let _ = std::fs::create_dir_all(p);
        }
        d.set_response_sensitive(gtk4::ResponseType::Ok, false);
        progress.set_visible(true);
        progress.set_text(Some("bağlanılıyor…"));

        // İlerleme: iş parçacığından kanal üzerinden.
        let (ptx, prx) = async_channel::unbounded::<(usize, usize)>();
        {
            let progress = progress.clone();
            glib::spawn_future_local(async move {
                while let Ok((n, total)) = prx.recv().await {
                    if total > 0 {
                        progress.set_fraction(n as f64 / total as f64);
                        progress.set_text(Some(&format!("{n} / {total} nesne")));
                    }
                }
            });
        }
        let (ctx2, d2, dest2) = (ctx.clone(), d.clone(), dest.clone());
        let retry_url = u.clone();
        ctx.run_bg(
            move || {
                branch_core::repo::clone(&retry_url, &dest2, &|p| {
                    let _ = ptx.send_blocking((p.objects, p.total_objects));
                })
                .map(|_| dest2)
                .map_err(UiError::from)
            },
            move |r| match r {
                Ok(path) => {
                    d2.close();
                    ctx2.emit(AppEvent::OpenRepo(path));
                    ctx2.say("✓ klonlandı");
                }
                Err(e) => {
                    d2.set_response_sensitive(gtk4::ResponseType::Ok, true);
                    dialogs::show_error(&ctx2, &e, None);
                }
            },
        );
    });
    dlg.present();
}

/// Tek tıkla GitHub'da yayınla.
pub fn publish_dialog(ctx: &SharedCtx) {
    if !github::auth::has_token() {
        return dialogs::show_error(
            ctx,
            &UiError {
                msg: "Yayınlamak için GitHub'a giriş yapmalısınız.".into(),
                kind: branch_core::ErrorKind::Auth,
            },
            None,
        );
    }
    let Some(path) = ctx.repo_path.borrow().clone() else {
        return ctx.say("önce bir depo seçin");
    };
    let dlg = dialogs::base_dialog(ctx.parent().as_ref(), "GitHub'da yayınla", 460, 0);
    let c = dlg.content_area();
    let default_name = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let name = Entry::builder().text(&default_name).build();
    let desc = Entry::builder()
        .placeholder_text("açıklama (isteğe bağlı)")
        .build();
    let private = CheckButton::builder()
        .label("Özel depo (yalnız siz ve davet ettikleriniz)")
        .active(ctx.cfg.borrow().github.default_private)
        .build();
    c.append(&Label::builder().label("Depo adı").xalign(0.0).build());
    c.append(&name);
    c.append(&Label::builder().label("Açıklama").xalign(0.0).build());
    c.append(&desc);
    c.append(&private);
    c.append(
        &Label::builder()
            .label("GitHub'da depo oluşturulur, “origin” uzak adresi eklenir ve mevcut dal itilir.")
            .wrap(true)
            .xalign(0.0)
            .max_width_chars(50)
            .css_classes(["dim-label"])
            .build(),
    );
    dlg.add_button("Vazgeç", gtk4::ResponseType::Cancel);
    dlg.add_button("Yayınla", gtk4::ResponseType::Ok)
        .add_css_class("suggested-action");
    let ctx = ctx.clone();
    dlg.connect_response(move |d, resp| {
        if resp != gtk4::ResponseType::Ok {
            d.close();
            return;
        }
        let n = name.text().trim().to_string();
        if n.is_empty() {
            name.add_css_class("error");
            return;
        }
        let req = GhCreateRepo {
            name: n,
            description: Some(desc.text().trim().to_string()).filter(|s| !s.is_empty()),
            private: private.is_active(),
            auto_init: false,
        };
        let cfg = ctx.cfg.borrow().clone();
        let path = path.clone();
        d.set_response_sensitive(gtk4::ResponseType::Ok, false);
        let (ctx2, d2) = (ctx.clone(), d.clone());
        ctx.run_bg(
            move || -> BgResult<GhRepo> {
                let gh = github::auth::client(&cfg)?;
                let mut repo = branch_core::repo::open(&path)?;
                Ok(github::repos::publish(&gh, &mut repo, &req)?)
            },
            move |r| match r {
                Ok(repo) => {
                    d2.close();
                    ctx2.emit(AppEvent::Message {
                        text: format!("✓ yayınlandı: {}", repo.html_url),
                        refresh: true,
                    });
                }
                Err(e) => {
                    d2.set_response_sensitive(gtk4::ResponseType::Ok, true);
                    dialogs::show_error(&ctx2, &e, None);
                }
            },
        );
    });
    dlg.present();
}

// ---------------------------------------------------------------------------
// Issues
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct IssuesView {
    ctx: SharedCtx,
    root: Paned,
    state_dd: DropDown,
    labels: Entry,
    search: Entry,
    list: ListBox,
    banner: Label,
    detail: GtkBox,
    issues: Rc<RefCell<Vec<GhIssue>>>,
    shown: Rc<RefCell<Vec<GhIssue>>>,
    loaded_for: Rc<RefCell<Option<String>>>,
    current: Rc<RefCell<Option<u64>>>,
}

impl IssuesView {
    pub fn new(ctx: &SharedCtx) -> Self {
        let root = Paned::new(Orientation::Horizontal);
        root.set_shrink_start_child(false);
        root.set_shrink_end_child(false);
        root.set_position(360);
        let left = GtkBox::new(Orientation::Vertical, 6);
        set_margins(&left, 6);
        let bar = GtkBox::new(Orientation::Horizontal, 6);
        let state_dd = DropDown::from_strings(&["Açık", "Kapalı", "Tümü"]);
        let refresh = Button::builder()
            .icon_name(crate::ui::icons::FETCH)
            .tooltip_text("Yenile")
            .build();
        let new_btn = Button::builder()
            .label("Yeni issue…")
            .css_classes(["suggested-action"])
            .hexpand(true)
            .halign(gtk4::Align::End)
            .build();
        bar.append(&state_dd);
        bar.append(&refresh);
        bar.append(&new_btn);
        let labels = Entry::builder()
            .placeholder_text("etiket filtresi (virgülle: bug,ui)")
            .build();
        let search = gtk4::SearchEntry::builder()
            .placeholder_text("başlıkta ya da #numarada ara")
            .build();
        let banner = Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label"])
            .visible(false)
            .build();
        let list = ListBox::new();
        list.add_css_class("boxed-list");
        left.append(&bar);
        left.append(&labels);
        left.append(&search);
        left.append(&banner);
        left.append(
            &ScrolledWindow::builder()
                .child(&list)
                .vexpand(true)
                .hscrollbar_policy(gtk4::PolicyType::Never)
                .build(),
        );
        root.set_start_child(Some(&left));

        let detail = GtkBox::new(Orientation::Vertical, 8);
        set_margins(&detail, 8);
        detail.append(&placeholder_label(
            "Ayrıntıları görmek için bir issue seçin",
        ));
        root.set_end_child(Some(
            &ScrolledWindow::builder()
                .child(&detail)
                .hscrollbar_policy(gtk4::PolicyType::Never)
                .build(),
        ));

        // SearchEntry, Entry değildir; ortak Editable üzerinden metin okunur.
        let search_entry = Entry::new();
        let view = IssuesView {
            ctx: ctx.clone(),
            root,
            state_dd,
            labels,
            search: search_entry,
            list,
            banner,
            detail,
            issues: Rc::new(RefCell::new(Vec::new())),
            shown: Rc::new(RefCell::new(Vec::new())),
            loaded_for: Rc::new(RefCell::new(None)),
            current: Rc::new(RefCell::new(None)),
        };
        {
            let v = view.clone();
            search.connect_search_changed(move |s| {
                v.search.set_text(&s.text());
                v.apply_filter();
            });
        }
        let v = view.clone();
        refresh.connect_clicked(move |_| v.reload());
        let v = view.clone();
        view.state_dd.connect_selected_notify(move |_| v.reload());
        let v = view.clone();
        view.labels.connect_activate(move |_| v.reload());
        let v = view.clone();
        new_btn.connect_clicked(move |_| v.new_issue_dialog());
        let v = view.clone();
        view.list.connect_row_activated(move |_, row| {
            let issue = v.shown.borrow().get(row.index() as usize).cloned();
            if let Some(i) = issue {
                v.open(i.number);
            }
        });
        view
    }

    pub fn widget(&self) -> &Paned {
        &self.root
    }

    /// Depo değişti: önbelleği geçersiz kıl.
    pub fn invalidate(&self) {
        *self.loaded_for.borrow_mut() = None;
    }

    /// Sekme görünür olduğunda bir kez yükle.
    pub fn ensure_loaded(&self) {
        let cur = self.ctx.repo_path.borrow().clone();
        if cur.is_some() && *self.loaded_for.borrow() != cur {
            self.reload();
        }
    }

    pub fn reload(&self) {
        let path = self.ctx.repo_path.borrow().clone();
        *self.loaded_for.borrow_mut() = path.clone();
        let cfg = self.ctx.cfg.borrow().clone();
        let state = match self.state_dd.selected() {
            1 => github::issues::IssueState::Closed,
            2 => github::issues::IssueState::All,
            _ => github::issues::IssueState::Open,
        };
        let labels: Vec<String> = self
            .labels
            .text()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.banner.set_visible(true);
        self.banner.set_text("yükleniyor…");
        let v = self.clone();
        self.ctx.run_bg(
            move || -> BgResult<(String, Vec<GhIssue>)> {
                let (gh, full) = gh_target(&cfg, path)?;
                let list = github::issues::list(&gh, &full, state, &labels, "", 1, 100)?;
                Ok((full, list))
            },
            move |r| match r {
                Ok((full, list)) => {
                    v.banner.set_text(&format!("{full} · {} issue", list.len()));
                    *v.issues.borrow_mut() = list;
                    v.apply_filter();
                }
                Err(e) => {
                    v.issues.borrow_mut().clear();
                    v.shown.borrow_mut().clear();
                    v.banner.set_visible(false);
                    clear_list(&v.list);
                    let v2 = v.clone();
                    v.list.append(&github_empty_state(
                        &v.ctx,
                        &e,
                        Rc::new(move || v2.reload()),
                    ));
                }
            },
        );
    }

    fn apply_filter(&self) {
        let q = self.search.text().to_lowercase();
        let q = q.trim_start_matches('#').to_string();
        let shown: Vec<GhIssue> = self
            .issues
            .borrow()
            .iter()
            .filter(|i| {
                q.is_empty() || i.title.to_lowercase().contains(&q) || i.number.to_string() == q
            })
            .cloned()
            .collect();
        clear_list(&self.list);
        if shown.is_empty() {
            self.list.append(&placeholder_label("Issue yok"));
        }
        for i in &shown {
            let b = GtkBox::new(Orientation::Vertical, 2);
            set_margins(&b, 5);
            let top = GtkBox::new(Orientation::Horizontal, 6);
            top.append(
                &Label::builder()
                    .label(if i.state == "open" { "●" } else { "✓" })
                    .css_classes([if i.state == "open" {
                        "state-open"
                    } else {
                        "state-closed"
                    }])
                    .build(),
            );
            top.append(
                &Label::builder()
                    .label(format!("#{} {}", i.number, i.title))
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .build(),
            );
            if i.comments > 0 {
                top.append(
                    &Label::builder()
                        .label(format!("💬 {}", i.comments))
                        .css_classes(["dim-label", "caption"])
                        .build(),
                );
            }
            b.append(&top);
            let meta = GtkBox::new(Orientation::Horizontal, 4);
            meta.append(
                &Label::builder()
                    .label(format!(
                        "{} · {}",
                        i.user.as_ref().map(|u| u.login.as_str()).unwrap_or("?"),
                        rel_iso(i.updated_at.as_deref())
                    ))
                    .css_classes(["dim-label", "caption"])
                    .build(),
            );
            for l in &i.labels {
                meta.append(&label_chip(&l.name, &l.color));
            }
            b.append(&meta);
            self.list.append(&b);
        }
        *self.shown.borrow_mut() = shown;
    }

    fn open(&self, number: u64) {
        *self.current.borrow_mut() = Some(number);
        let cfg = self.ctx.cfg.borrow().clone();
        let path = self.ctx.repo_path.borrow().clone();
        clear_box(&self.detail);
        self.detail.append(&placeholder_label("yükleniyor…"));
        let v = self.clone();
        self.ctx.run_bg(
            move || -> BgResult<(String, GhIssue, Vec<GhComment>)> {
                let (gh, full) = gh_target(&cfg, path)?;
                let i = github::issues::get(&gh, &full, number)?;
                let c = github::issues::comments(&gh, &full, number)?;
                Ok((full, i, c))
            },
            move |r| {
                if *v.current.borrow() != Some(number) {
                    return;
                }
                match r {
                    Ok((full, i, c)) => v.render_detail(&full, &i, &c),
                    Err(e) => {
                        clear_box(&v.detail);
                        v.detail.append(&wrap_label(&e.msg));
                    }
                }
            },
        );
    }

    fn render_detail(&self, full: &str, i: &GhIssue, comments: &[GhComment]) {
        let d = &self.detail;
        clear_box(d);
        d.append(
            &Label::builder()
                .label(format!("{}  #{}", i.title, i.number))
                .xalign(0.0)
                .wrap(true)
                .selectable(true)
                .css_classes(["title-3"])
                .build(),
        );
        let meta = GtkBox::new(Orientation::Horizontal, 6);
        meta.append(
            &Label::builder()
                .label(if i.state == "open" {
                    "Açık"
                } else {
                    "Kapalı"
                })
                .css_classes([
                    "ref-badge",
                    if i.state == "open" {
                        "state-open-badge"
                    } else {
                        "state-closed-badge"
                    },
                ])
                .build(),
        );
        meta.append(
            &Label::builder()
                .label(format!(
                    "{} açtı · {}",
                    i.user.as_ref().map(|u| u.login.as_str()).unwrap_or("?"),
                    rel_iso(i.created_at.as_deref())
                ))
                .css_classes(["dim-label"])
                .build(),
        );
        for l in &i.labels {
            meta.append(&label_chip(&l.name, &l.color));
        }
        d.append(&meta);

        let actions = GtkBox::new(Orientation::Horizontal, 6);
        let toggle = Button::with_label(if i.state == "open" {
            "Issue'yu kapat"
        } else {
            "Yeniden aç"
        });
        let web = crate::ui::icons::button(crate::ui::icons::EXTERNAL, "Tarayıcıda aç");
        actions.append(&toggle);
        actions.append(&web);
        d.append(&actions);
        {
            let url = i.html_url.clone();
            let ctx = self.ctx.clone();
            web.connect_clicked(move |_| open_url(ctx.parent().as_ref(), &url));
        }
        {
            let (v, full, number, open) =
                (self.clone(), full.to_string(), i.number, i.state != "open");
            toggle.connect_clicked(move |b| {
                b.set_sensitive(false);
                let cfg = v.ctx.cfg.borrow().clone();
                let (v2, full) = (v.clone(), full.clone());
                v.ctx.run_bg(
                    move || -> BgResult<()> {
                        let gh = github::auth::client(&cfg)?;
                        github::issues::set_state(&gh, &full, number, open)?;
                        Ok(())
                    },
                    move |r| match r {
                        Ok(()) => {
                            v2.open(number);
                            v2.reload();
                        }
                        Err(e) => dialogs::show_error(&v2.ctx, &e, None),
                    },
                );
            });
        }

        let body = i.body.as_deref().unwrap_or("").trim();
        let body_card = GtkBox::new(Orientation::Vertical, 0);
        body_card.add_css_class("card-box");
        body_card.append(&wrap_label(if body.is_empty() {
            "(açıklama yok)"
        } else {
            body
        }));
        d.append(&body_card);

        d.append(
            &Label::builder()
                .label(format!("Yorumlar ({})", comments.len()))
                .xalign(0.0)
                .css_classes(["section-title"])
                .build(),
        );
        for c in comments {
            d.append(&comment_card(c));
        }
        let (view, sc) = scrolled_text(90);
        d.append(&sc);
        let send = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::COMMENT,
                "Yorum yap",
            ))
            .css_classes(["suggested-action"])
            .halign(gtk4::Align::End)
            .build();
        d.append(&send);
        let (v, full, number) = (self.clone(), full.to_string(), i.number);
        send.connect_clicked(move |b| {
            let text = text_of(&view).trim().to_string();
            if text.is_empty() {
                return;
            }
            b.set_sensitive(false);
            let cfg = v.ctx.cfg.borrow().clone();
            let (v2, full, b2) = (v.clone(), full.clone(), b.clone());
            v.ctx.run_bg(
                move || -> BgResult<()> {
                    let gh = github::auth::client(&cfg)?;
                    github::issues::add_comment(&gh, &full, number, &text)?;
                    Ok(())
                },
                move |r| match r {
                    Ok(()) => v2.open(number),
                    Err(e) => {
                        b2.set_sensitive(true);
                        dialogs::show_error(&v2.ctx, &e, None);
                    }
                },
            );
        });
    }

    fn new_issue_dialog(&self) {
        let dlg = dialogs::base_dialog(self.ctx.parent().as_ref(), "Yeni issue", 560, 460);
        let c = dlg.content_area();
        let title = Entry::builder().placeholder_text("başlık").build();
        let labels = Entry::builder()
            .placeholder_text("etiketler (virgülle, isteğe bağlı)")
            .build();
        let (body, sc) = scrolled_text(220);
        sc.set_vexpand(true);
        c.append(&title);
        c.append(&sc);
        c.append(&labels);
        dlg.add_button("Vazgeç", gtk4::ResponseType::Cancel);
        dlg.add_button("Oluştur", gtk4::ResponseType::Ok)
            .add_css_class("suggested-action");
        let v = self.clone();
        dlg.connect_response(move |d, resp| {
            if resp != gtk4::ResponseType::Ok {
                d.close();
                return;
            }
            let t = title.text().trim().to_string();
            if t.is_empty() {
                title.add_css_class("error");
                return;
            }
            let b = text_of(&body);
            let ls: Vec<String> = labels
                .text()
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let cfg = v.ctx.cfg.borrow().clone();
            let path = v.ctx.repo_path.borrow().clone();
            d.set_response_sensitive(gtk4::ResponseType::Ok, false);
            let (v2, d2) = (v.clone(), d.clone());
            v.ctx.run_bg(
                move || -> BgResult<GhIssue> {
                    let (gh, full) = gh_target(&cfg, path)?;
                    Ok(github::issues::create(&gh, &full, &t, &b, &ls)?)
                },
                move |r| match r {
                    Ok(i) => {
                        d2.close();
                        v2.reload();
                        v2.open(i.number);
                        v2.ctx.say(format!("✓ issue #{} oluşturuldu", i.number));
                    }
                    Err(e) => {
                        d2.set_response_sensitive(gtk4::ResponseType::Ok, true);
                        dialogs::show_error(&v2.ctx, &e, None);
                    }
                },
            );
        });
        dlg.present();
    }
}

/// Shift tarzı boş durum: büyük ikon, başlık, açıklama ve duruma göre eylem.
fn github_empty_state(ctx: &SharedCtx, e: &UiError, retry: Rc<dyn Fn()>) -> gtk4::ListBoxRow {
    use crate::ui::icons;
    let no_remote = e.msg.contains("uzak adresi yok");
    let (icon, title, text, action): (&str, &str, String, &str) =
        if e.kind == branch_core::ErrorKind::Auth {
            (
                icons::GITHUB,
                "GitHub'a bağlı değilsiniz",
                "Pull Request ve Issues için hesabınızla giriş yapın.".into(),
                "Giriş yap…",
            )
        } else if no_remote {
            (
                icons::PUBLISH,
                "Bu depo GitHub'da değil",
                "Yayınlayınca Pull Request ve Issues burada görünür.".into(),
                "GitHub'da yayınla…",
            )
        } else {
            (
                icons::WARNING,
                "Yüklenemedi",
                format!("{}\n{}", e.msg, dialogs::error_hint(e.kind)),
                "Tekrar dene",
            )
        };
    let b = GtkBox::new(Orientation::Vertical, 8);
    b.set_valign(gtk4::Align::Center);
    b.set_margin_top(48);
    b.set_margin_bottom(48);
    b.set_margin_start(16);
    b.set_margin_end(16);
    let img = gtk4::Image::from_icon_name(icon);
    img.set_pixel_size(40);
    img.add_css_class("dim-label");
    b.append(&img);
    b.append(
        &Label::builder()
            .label(title)
            .css_classes(["title-4"])
            .build(),
    );
    b.append(
        &Label::builder()
            .label(&text)
            .wrap(true)
            .justify(gtk4::Justification::Center)
            .css_classes(["dim-label"])
            .build(),
    );
    let btn = Button::builder()
        .label(action)
        .halign(gtk4::Align::Center)
        .margin_top(6)
        .css_classes(["suggested-action"])
        .build();
    let ctx = ctx.clone();
    let kind = e.kind;
    btn.connect_clicked(move |_| {
        if kind == branch_core::ErrorKind::Auth {
            account_dialog(&ctx)
        } else if no_remote {
            publish_dialog(&ctx)
        } else {
            retry()
        }
    });
    b.append(&btn);
    gtk4::ListBoxRow::builder()
        .child(&b)
        .activatable(false)
        .selectable(false)
        .build()
}

fn clear_box(b: &GtkBox) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

/// GitHub etiket rengiyle küçük rozet.
fn label_chip(name: &str, color: &str) -> Label {
    let l = Label::builder()
        .label(name)
        .css_classes(["ref-badge"])
        .build();
    if color.len() == 6 && color.chars().all(|c| c.is_ascii_hexdigit()) {
        let css = gtk4::CssProvider::new();
        css.load_from_string(&format!(
            "label {{ background: alpha(#{color}, 0.25); border: 1px solid alpha(#{color}, 0.7); }}"
        ));
        #[allow(deprecated)]
        l.style_context()
            .add_provider(&css, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
    l
}

// ---------------------------------------------------------------------------
// Pull Request'ler
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct PullsView {
    ctx: SharedCtx,
    root: Paned,
    state_dd: DropDown,
    list: ListBox,
    banner: Label,
    detail: GtkBox,
    pulls: Rc<RefCell<Vec<GhPull>>>,
    loaded_for: Rc<RefCell<Option<String>>>,
    current: Rc<RefCell<Option<u64>>>,
}

impl PullsView {
    pub fn new(ctx: &SharedCtx) -> Self {
        let root = Paned::new(Orientation::Horizontal);
        root.set_shrink_start_child(false);
        root.set_shrink_end_child(false);
        root.set_position(360);
        let left = GtkBox::new(Orientation::Vertical, 6);
        set_margins(&left, 6);
        let bar = GtkBox::new(Orientation::Horizontal, 6);
        let state_dd = DropDown::from_strings(&["Açık", "Kapalı", "Tümü"]);
        let refresh = Button::builder()
            .icon_name(crate::ui::icons::FETCH)
            .tooltip_text("Yenile")
            .build();
        let new_btn = Button::builder()
            .label("Yeni Pull Request…")
            .css_classes(["suggested-action"])
            .hexpand(true)
            .halign(gtk4::Align::End)
            .build();
        bar.append(&state_dd);
        bar.append(&refresh);
        bar.append(&new_btn);
        let banner = Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label"])
            .build();
        let list = ListBox::new();
        list.add_css_class("boxed-list");
        left.append(&bar);
        left.append(&banner);
        left.append(
            &ScrolledWindow::builder()
                .child(&list)
                .vexpand(true)
                .hscrollbar_policy(gtk4::PolicyType::Never)
                .build(),
        );
        root.set_start_child(Some(&left));
        let detail = GtkBox::new(Orientation::Vertical, 8);
        set_margins(&detail, 8);
        detail.append(&placeholder_label(
            "Ayrıntıları görmek için bir Pull Request seçin",
        ));
        root.set_end_child(Some(&detail));

        let view = PullsView {
            ctx: ctx.clone(),
            root,
            state_dd,
            list,
            banner,
            detail,
            pulls: Rc::new(RefCell::new(Vec::new())),
            loaded_for: Rc::new(RefCell::new(None)),
            current: Rc::new(RefCell::new(None)),
        };
        let v = view.clone();
        refresh.connect_clicked(move |_| v.reload());
        let v = view.clone();
        view.state_dd.connect_selected_notify(move |_| v.reload());
        let v = view.clone();
        new_btn.connect_clicked(move |_| v.new_pr_dialog());
        let v = view.clone();
        view.list.connect_row_activated(move |_, row| {
            let pr = v.pulls.borrow().get(row.index() as usize).cloned();
            if let Some(p) = pr {
                v.open(p.number);
            }
        });
        view
    }

    pub fn widget(&self) -> &Paned {
        &self.root
    }

    pub fn invalidate(&self) {
        *self.loaded_for.borrow_mut() = None;
    }

    pub fn ensure_loaded(&self) {
        let cur = self.ctx.repo_path.borrow().clone();
        if cur.is_some() && *self.loaded_for.borrow() != cur {
            self.reload();
        }
    }

    pub fn reload(&self) {
        let path = self.ctx.repo_path.borrow().clone();
        *self.loaded_for.borrow_mut() = path.clone();
        let cfg = self.ctx.cfg.borrow().clone();
        let state = match self.state_dd.selected() {
            1 => github::pulls::PullState::Closed,
            2 => github::pulls::PullState::All,
            _ => github::pulls::PullState::Open,
        };
        self.banner.set_text("yükleniyor…");
        let v = self.clone();
        self.ctx.run_bg(
            move || -> BgResult<(String, Vec<GhPull>)> {
                let (gh, full) = gh_target(&cfg, path)?;
                Ok((
                    full.clone(),
                    github::pulls::list(&gh, &full, state, 1, 100)?,
                ))
            },
            move |r| {
                clear_list(&v.list);
                match r {
                    Ok((full, list)) => {
                        v.banner.set_text(&format!("{full} · {} PR", list.len()));
                        if list.is_empty() {
                            v.list.append(&placeholder_label("Pull Request yok"));
                        }
                        for p in &list {
                            let b = GtkBox::new(Orientation::Vertical, 2);
                            set_margins(&b, 5);
                            let (icon, css) = if p.merged {
                                ("⇄", "state-merged")
                            } else if p.state == "open" {
                                ("●", "state-open")
                            } else {
                                ("✕", "state-closed")
                            };
                            let top = GtkBox::new(Orientation::Horizontal, 6);
                            top.append(&Label::builder().label(icon).css_classes([css]).build());
                            top.append(
                                &Label::builder()
                                    .label(format!(
                                        "#{} {}{}",
                                        p.number,
                                        p.title,
                                        if p.draft { " (taslak)" } else { "" }
                                    ))
                                    .xalign(0.0)
                                    .hexpand(true)
                                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                                    .build(),
                            );
                            b.append(&top);
                            let refs = match (&p.head, &p.base) {
                                (Some(h), Some(bb)) => format!("{} → {}", h.ref_name, bb.ref_name),
                                _ => String::new(),
                            };
                            b.append(
                                &Label::builder()
                                    .label(format!(
                                        "{} · {} · {}",
                                        p.user.as_ref().map(|u| u.login.as_str()).unwrap_or("?"),
                                        refs,
                                        rel_iso(p.created_at.as_deref())
                                    ))
                                    .xalign(0.0)
                                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                                    .css_classes(["dim-label", "caption"])
                                    .build(),
                            );
                            v.list.append(&b);
                        }
                        *v.pulls.borrow_mut() = list;
                    }
                    Err(e) => {
                        v.pulls.borrow_mut().clear();
                        v.banner.set_text("");
                        let v2 = v.clone();
                        v.list.append(&github_empty_state(
                            &v.ctx,
                            &e,
                            Rc::new(move || v2.reload()),
                        ));
                    }
                }
            },
        );
    }

    fn open(&self, number: u64) {
        *self.current.borrow_mut() = Some(number);
        let cfg = self.ctx.cfg.borrow().clone();
        let path = self.ctx.repo_path.borrow().clone();
        clear_box(&self.detail);
        self.detail.append(&placeholder_label("yükleniyor…"));
        let v = self.clone();
        type Files = Vec<branch_core::diff::FileDiff>;
        self.ctx.run_bg(
            move || -> BgResult<(String, GhPull, Vec<GhComment>, Files)> {
                let (gh, full) = gh_target(&cfg, path)?;
                let p = github::pulls::get(&gh, &full, number)?;
                let c = github::pulls::comments(&gh, &full, number)?;
                let files: Files = github::pulls::files(&gh, &full, number)?
                    .into_iter()
                    .flat_map(|(meta, parsed)| {
                        if parsed.is_empty() {
                            // patch yok (ikili/çok büyük): başlık olarak göster.
                            vec![branch_core::diff::FileDiff {
                                old_path: None,
                                new_path: format!(
                                    "{} (+{} −{})",
                                    meta.filename, meta.additions, meta.deletions
                                ),
                                kind: branch_core::diff::ChangeKind::Modified,
                                binary: true,
                                hunks: Vec::new(),
                            }]
                        } else {
                            parsed
                                .into_iter()
                                .map(|mut f| {
                                    if f.new_path.is_empty() {
                                        f.new_path = meta.filename.clone();
                                    }
                                    f
                                })
                                .collect()
                        }
                    })
                    .collect();
                Ok((full, p, c, files))
            },
            move |r| {
                if *v.current.borrow() != Some(number) {
                    return;
                }
                match r {
                    Ok((full, p, c, f)) => v.render_detail(&full, &p, &c, &f),
                    Err(e) => {
                        clear_box(&v.detail);
                        v.detail.append(&wrap_label(&e.msg));
                    }
                }
            },
        );
    }

    fn render_detail(
        &self,
        full: &str,
        p: &GhPull,
        comments: &[GhComment],
        files: &[branch_core::diff::FileDiff],
    ) {
        let d = &self.detail;
        clear_box(d);
        d.append(
            &Label::builder()
                .label(format!("{}  #{}", p.title, p.number))
                .xalign(0.0)
                .wrap(true)
                .selectable(true)
                .css_classes(["title-3"])
                .build(),
        );
        let refs = match (&p.head, &p.base) {
            (Some(h), Some(b)) => format!("{} → {}", h.label, b.label),
            _ => String::new(),
        };
        let state = if p.merged {
            "Birleştirildi"
        } else if p.state == "open" {
            if p.draft { "Taslak" } else { "Açık" }
        } else {
            "Kapalı"
        };
        d.append(
            &Label::builder()
                .label(format!(
                    "{state} · {} · {refs} · {}",
                    p.user.as_ref().map(|u| u.login.as_str()).unwrap_or("?"),
                    rel_iso(p.created_at.as_deref())
                ))
                .xalign(0.0)
                .wrap(true)
                .css_classes(["dim-label"])
                .build(),
        );

        let actions = GtkBox::new(Orientation::Horizontal, 6);
        let web = crate::ui::icons::button(crate::ui::icons::EXTERNAL, "Tarayıcıda aç");
        {
            let (url, ctx) = (p.html_url.clone(), self.ctx.clone());
            web.connect_clicked(move |_| open_url(ctx.parent().as_ref(), &url));
        }
        actions.append(&web);
        if p.state == "open" && !p.merged {
            let method = DropDown::from_strings(&["Merge commit", "Squash", "Rebase"]);
            let merge = Button::builder()
                .label("Birleştir…")
                .css_classes(["suggested-action"])
                .build();
            actions.append(&method);
            actions.append(&merge);
            let (v, full, number, title) =
                (self.clone(), full.to_string(), p.number, p.title.clone());
            merge.connect_clicked(move |_| {
                let m = match method.selected() {
                    1 => github::pulls::MergeMethod::Squash,
                    2 => github::pulls::MergeMethod::Rebase,
                    _ => github::pulls::MergeMethod::Merge,
                };
                let (v2, full) = (v.clone(), full.clone());
                dialogs::confirm(
                    v.ctx.parent().as_ref(),
                    "Pull Request'i birleştir",
                    &format!("#{number} “{title}” GitHub üzerinde hedef dala birleştirilecek. Sonra yerel dalı güncellemek için Çek (pull) yapın."),
                    move || {
                        let cfg = v2.ctx.cfg.borrow().clone();
                        let v3 = v2.clone();
                        v2.ctx.run_bg(
                            move || -> BgResult<()> {
                                let gh = github::auth::client(&cfg)?;
                                Ok(github::pulls::merge(&gh, &full, number, m, None)?)
                            },
                            move |r| match r {
                                Ok(()) => {
                                    v3.ctx.say(format!("✓ PR #{number} birleştirildi"));
                                    v3.reload();
                                    v3.open(number);
                                }
                                Err(e) => dialogs::show_error(&v3.ctx, &e, None),
                            },
                        );
                    },
                );
            });
        }
        d.append(&actions);

        let nb = gtk4::Notebook::new();
        nb.set_vexpand(true);

        // Konuşma sekmesi.
        let conv = GtkBox::new(Orientation::Vertical, 8);
        set_margins(&conv, 6);
        let body = p.body.as_deref().unwrap_or("").trim();
        let card = GtkBox::new(Orientation::Vertical, 0);
        card.add_css_class("card-box");
        card.append(&wrap_label(if body.is_empty() {
            "(açıklama yok)"
        } else {
            body
        }));
        conv.append(&card);
        for c in comments {
            conv.append(&comment_card(c));
        }
        conv.append(
            &Label::builder()
                .label("Yorum / inceleme")
                .xalign(0.0)
                .css_classes(["section-title"])
                .build(),
        );
        let (view, sc) = scrolled_text(90);
        conv.append(&sc);
        let row = GtkBox::new(Orientation::Horizontal, 6);
        row.set_halign(gtk4::Align::End);
        let btns = [
            ("Yorum yap", None),
            (
                "Değişiklik iste",
                Some(github::pulls::ReviewEvent::RequestChanges),
            ),
            ("Onayla", Some(github::pulls::ReviewEvent::Approve)),
        ];
        for (label, ev) in btns {
            let b = Button::with_label(label);
            if matches!(ev, Some(github::pulls::ReviewEvent::Approve)) {
                b.add_css_class("suggested-action");
            }
            let (v, full, number, view) = (self.clone(), full.to_string(), p.number, view.clone());
            b.connect_clicked(move |_| {
                let text = text_of(&view).trim().to_string();
                if text.is_empty() && !matches!(ev, Some(github::pulls::ReviewEvent::Approve)) {
                    v.ctx.say("yorum metni boş olamaz");
                    return;
                }
                let cfg = v.ctx.cfg.borrow().clone();
                let (v2, full) = (v.clone(), full.clone());
                v.ctx.run_bg(
                    move || -> BgResult<()> {
                        let gh = github::auth::client(&cfg)?;
                        match ev {
                            None => github::issues::add_comment(&gh, &full, number, &text)
                                .map(|_| ())?,
                            Some(e) => github::pulls::create_review(&gh, &full, number, e, &text)?,
                        }
                        Ok(())
                    },
                    move |r| match r {
                        Ok(()) => v2.open(number),
                        Err(e) => dialogs::show_error(&v2.ctx, &e, None),
                    },
                );
            });
            row.append(&b);
        }
        conv.append(&row);
        nb.append_page(
            &ScrolledWindow::builder()
                .child(&conv)
                .hscrollbar_policy(gtk4::PolicyType::Never)
                .build(),
            Some(&Label::new(Some(&format!("Konuşma ({})", comments.len())))),
        );

        // Dosyalar sekmesi.
        let dv = DiffView::new(&self.ctx);
        dv.show_files(files, "Değişen dosya yok");
        nb.append_page(
            dv.widget(),
            Some(&Label::new(Some(&format!("Dosyalar ({})", files.len())))),
        );
        d.append(&nb);
    }

    fn new_pr_dialog(&self) {
        let Some(Ok(repo)) = self.ctx.repo() else {
            return self.ctx.say("önce bir depo seçin");
        };
        let head = repo
            .head()
            .ok()
            .and_then(|h| h.shorthand().map(|s| s.to_string()))
            .unwrap_or_default();
        let has_upstream = repo
            .branch_upstream_name(&format!("refs/heads/{head}"))
            .is_ok();
        let remote_branches: Vec<String> = branch_core::branches::list(&repo)
            .map(|l| {
                l.remote
                    .iter()
                    .filter_map(|b| b.name.split_once('/').map(|(_, n)| n.to_string()))
                    .filter(|n| n != "HEAD" && *n != head)
                    .collect()
            })
            .unwrap_or_default();
        let mut bases = remote_branches;
        bases.sort();
        bases.dedup();
        for pref in ["develop", "master", "main"] {
            if let Some(i) = bases.iter().position(|b| b == pref) {
                let b = bases.remove(i);
                bases.insert(0, b);
            }
        }
        if bases.is_empty() {
            bases.push("main".into());
        }

        let dlg = dialogs::base_dialog(self.ctx.parent().as_ref(), "Yeni Pull Request", 580, 500);
        let c = dlg.content_area();
        c.append(
            &Label::builder()
                .label(format!("Kaynak dal: {head}"))
                .xalign(0.0)
                .css_classes(["section-title"])
                .build(),
        );
        if !has_upstream {
            c.append(
                &Label::builder()
                    .label(
                        "⚠ Bu dal henüz itilmemiş. Oluşturmadan önce dal otomatik olarak itilecek.",
                    )
                    .wrap(true)
                    .xalign(0.0)
                    .css_classes(["warning"])
                    .build(),
            );
        }
        let base_refs: Vec<&str> = bases.iter().map(|s| s.as_str()).collect();
        let base_dd = DropDown::from_strings(&base_refs);
        let brow = GtkBox::new(Orientation::Horizontal, 6);
        brow.append(&Label::new(Some("Hedef dal:")));
        brow.append(&base_dd);
        c.append(&brow);
        let last_msg = repo
            .head()
            .ok()
            .and_then(|h| h.peel_to_commit().ok())
            .and_then(|c| c.summary().map(|s| s.to_string()))
            .unwrap_or_default();
        let title = Entry::builder()
            .text(&last_msg)
            .placeholder_text("başlık")
            .build();
        let (body, sc) = scrolled_text(200);
        sc.set_vexpand(true);
        let draft = CheckButton::with_label("Taslak olarak aç");
        draft.set_active(self.ctx.cfg.borrow().github.pr_draft_default);
        c.append(&title);
        c.append(&sc);
        c.append(&draft);
        dlg.add_button("Vazgeç", gtk4::ResponseType::Cancel);
        dlg.add_button("Pull Request oluştur", gtk4::ResponseType::Ok)
            .add_css_class("suggested-action");
        let v = self.clone();
        dlg.connect_response(move |d, resp| {
            if resp != gtk4::ResponseType::Ok {
                d.close();
                return;
            }
            let t = title.text().trim().to_string();
            if t.is_empty() || head.is_empty() {
                title.add_css_class("error");
                return;
            }
            let base = bases
                .get(base_dd.selected() as usize)
                .cloned()
                .unwrap_or_else(|| "main".into());
            let (b, is_draft, head) = (text_of(&body), draft.is_active(), head.clone());
            let cfg = v.ctx.cfg.borrow().clone();
            let path = v.ctx.repo_path.borrow().clone();
            d.set_response_sensitive(gtk4::ResponseType::Ok, false);
            let (v2, d2) = (v.clone(), d.clone());
            v.ctx.run_bg(
                move || -> BgResult<GhPull> {
                    let (gh, full) = gh_target(&cfg, path.clone())?;
                    if !has_upstream {
                        let mut repo = branch_core::repo::open(path.as_deref().unwrap_or("."))?;
                        branch_core::sync::push(&mut repo, "origin", &head, true, false)?;
                    }
                    Ok(github::pulls::create(
                        &gh, &full, &t, &head, &base, &b, is_draft,
                    )?)
                },
                move |r| match r {
                    Ok(p) => {
                        d2.close();
                        v2.reload();
                        v2.open(p.number);
                        v2.ctx.emit(AppEvent::Message {
                            text: format!("✓ PR #{} oluşturuldu", p.number),
                            refresh: true,
                        });
                    }
                    Err(e) => {
                        d2.set_response_sensitive(gtk4::ResponseType::Ok, true);
                        dialogs::show_error(&v2.ctx, &e, None);
                    }
                },
            );
        });
        dlg.present();
    }
}
