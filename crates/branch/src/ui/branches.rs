//! Dallar görünümü: yerel/uzak dal ve etiket listeleri ile eylem düğmeleri.

use crate::ui::app::{AppEvent, SharedCtx, UiError, clear_list, rel_time, set_margins};
use crate::ui::dialogs;
use branch_core::branches::{BranchInfo, BranchList, TagInfo};
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, CheckButton, Label, ListBox, ListBoxRow, Orientation, ScrolledWindow,
};
use std::cell::RefCell;
use std::rc::Rc;

/// Listelerden birinde yapılan seçim.
#[derive(Clone, PartialEq)]
enum Selection {
    /// Yerel dal adı ("main").
    Local(String),
    /// Uzak dal tam adı ("origin/main").
    Remote(String),
    Tag(String),
}

#[derive(Clone)]
pub struct BranchesView {
    ctx: SharedCtx,
    root: GtkBox,
    local_list: ListBox,
    remote_list: ListBox,
    tag_list: ListBox,
    checkout_btn: Button,
    rename_btn: Button,
    delete_btn: Button,
    merge_btn: Button,
    tag_delete_btn: Button,
    rebase_btn: Button,
    tag_push_btn: Button,
    no_ff_check: CheckButton,
    data: Rc<RefCell<Option<BranchList>>>,
    selected: Rc<RefCell<Option<Selection>>>,
}

impl BranchesView {
    pub fn new(ctx: &SharedCtx) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 6);

        let new_btn = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::ADD,
                "Yeni dal…",
            ))
            .css_classes(["suggested-action"])
            .build();
        let checkout_btn = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::BRANCH,
                "Dala geç",
            ))
            .build();
        let rename_btn = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::EDIT,
                "Yeniden adlandır…",
            ))
            .build();
        let delete_btn = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::DELETE,
                "Sil…",
            ))
            .css_classes(["destructive-action"])
            .build();
        let merge_btn = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::MERGE,
                "Birleştir…",
            ))
            .build();
        let no_ff_check = CheckButton::builder()
            .label("--no-ff")
            .tooltip_text("Fast-forward mümkün olsa bile her zaman birleştirme commit'i oluştur")
            .build();
        let tag_new_btn = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::TAG,
                "Etiket…",
            ))
            .tooltip_text("HEAD'e etiket ekle")
            .build();
        let tag_delete_btn = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::DELETE,
                "Etiketi sil…",
            ))
            .build();

        // Shift tarzı kompakt araç çubuğu: birincil eylem + yumuşak düğmeler;
        // dal düzenleme ikonları sağda, etiket eylemleri Etiketler başlığında.
        for b in [&rename_btn, &delete_btn, &tag_new_btn, &tag_delete_btn] {
            if let Some(lbl) = b
                .child()
                .and_downcast::<GtkBox>()
                .and_then(|c| c.last_child())
            {
                lbl.set_visible(false);
            }
            b.add_css_class("flat");
        }
        rename_btn.set_tooltip_text(Some("Dalı yeniden adlandır…"));
        delete_btn.set_tooltip_text(Some("Dalı sil…"));
        delete_btn.remove_css_class("destructive-action");
        delete_btn.add_css_class("danger");
        tag_delete_btn.set_tooltip_text(Some("Seçili etiketi sil…"));
        tag_delete_btn.add_css_class("danger");
        let toolbar = GtkBox::new(Orientation::Horizontal, 6);
        toolbar.set_margin_bottom(6);
        toolbar.append(&new_btn);
        toolbar.append(&checkout_btn);
        toolbar.append(&merge_btn);
        let rebase_btn = crate::ui::icons::button(crate::ui::icons::MERGE, "Üzerine rebase…");
        rebase_btn.set_tooltip_text(Some(
            "Mevcut dalı seçili dalın üzerine yeniden uygula (rebase)",
        ));
        toolbar.append(&rebase_btn);
        toolbar.append(&no_ff_check);
        let sp = GtkBox::new(Orientation::Horizontal, 0);
        sp.set_hexpand(true);
        toolbar.append(&sp);
        toolbar.append(&rename_btn);
        toolbar.append(&delete_btn);
        root.append(&toolbar);

        let mk = || {
            let l = ListBox::new();
            l.add_css_class("boxed-list");
            l
        };
        let (local_list, remote_list, tag_list) = (mk(), mk(), mk());

        let body = GtkBox::new(Orientation::Vertical, 8);
        body.append(&section("Yerel dallar", &local_list));
        body.append(&section("Uzak dallar", &remote_list));
        let tag_push_btn =
            crate::ui::icons::icon_button(crate::ui::icons::PUSH_TAG, "Seçili etiketi uzağa it");
        let tags = section("Etiketler", &tag_list);
        if let Some(head) = tags.first_child() {
            let row = GtkBox::new(Orientation::Horizontal, 2);
            tags.remove(&head);
            head.set_hexpand(true);
            row.append(&head);
            row.append(&tag_new_btn);
            row.append(&tag_push_btn);
            row.append(&tag_delete_btn);
            tags.prepend(&row);
        }
        body.append(&tags);
        let scroll = ScrolledWindow::builder()
            .child(&body)
            .vexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        root.append(&scroll);

        let view = BranchesView {
            ctx: ctx.clone(),
            root,
            local_list,
            remote_list,
            tag_list,
            checkout_btn,
            rename_btn,
            delete_btn,
            merge_btn,
            tag_delete_btn,
            rebase_btn,
            tag_push_btn,
            no_ff_check,
            data: Rc::new(RefCell::new(None)),
            selected: Rc::new(RefCell::new(None)),
        };
        view.no_ff_check
            .set_active(ctx.cfg.borrow().git.no_ff_default);
        view.wire(new_btn, tag_new_btn);
        view.wire_extra();
        view.set_selection(None);
        view
    }

    pub fn widget(&self) -> &GtkBox {
        &self.root
    }

    fn wire(&self, new_btn: Button, tag_new_btn: Button) {
        // Bir listede seçim yapılınca diğerlerindeki seçim kaldırılır.
        let lists = [
            self.local_list.clone(),
            self.remote_list.clone(),
            self.tag_list.clone(),
        ];
        for (i, list) in lists.iter().enumerate() {
            let v = self.clone();
            let others: Vec<ListBox> = lists
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, l)| l.clone())
                .collect();
            list.connect_row_selected(move |_, row| {
                let Some(row) = row else { return };
                for o in &others {
                    o.unselect_all();
                }
                let idx = row.index() as usize;
                let sel = v.data.borrow().as_ref().and_then(|d| match i {
                    0 => d.local.get(idx).map(|b| Selection::Local(b.name.clone())),
                    1 => d.remote.get(idx).map(|b| Selection::Remote(b.name.clone())),
                    _ => d.tags.get(idx).map(|t| Selection::Tag(t.name.clone())),
                });
                v.set_selection(sel);
            });
        }

        // Yeni dal: oluştur ve geç (GitHub Desktop davranışı).
        let ctx = self.ctx.clone();
        new_btn.connect_clicked(move |_| {
            let ctx2 = ctx.clone();
            dialogs::input(
                ctx.parent().as_ref(),
                "Yeni dal (mevcut commit'ten)",
                "dal adı, örn. ozellik/giris",
                None,
                move |name| {
                    let repo = ctx2.repo_or_err();
                    ctx2.spawn(move || {
                        let r = repo.and_then(|repo| {
                            branch_core::branches::create(&repo, &name, None)?;
                            branch_core::branches::checkout(&repo, &name)
                        });
                        AppEvent::op_event("dal oluştur", r)
                    });
                },
            );
        });

        let v = self.clone();
        self.checkout_btn.connect_clicked(move |_| {
            let sel = v.selected.borrow().clone();
            let repo = v.ctx.repo_or_err();
            match sel {
                Some(Selection::Local(name)) => v.ctx.spawn(move || {
                    AppEvent::op_event(
                        "dal değiştir",
                        repo.and_then(|r| branch_core::branches::checkout(&r, &name)),
                    )
                }),
                Some(Selection::Remote(name)) => v.ctx.spawn(move || {
                    AppEvent::op_event(
                        "dal değiştir",
                        repo.and_then(|r| {
                            branch_core::branches::checkout_remote(&r, &name).map(|_| ())
                        }),
                    )
                }),
                _ => {}
            }
        });

        let v = self.clone();
        self.rename_btn.connect_clicked(move |_| {
            let Some(Selection::Local(old)) = v.selected.borrow().clone() else {
                return;
            };
            let ctx = v.ctx.clone();
            let old2 = old.clone();
            dialogs::input(
                ctx.parent().as_ref(),
                "Dalı yeniden adlandır",
                "yeni ad",
                Some(&old),
                {
                    let ctx = ctx.clone();
                    move |new| {
                        let repo = ctx.repo_or_err();
                        ctx.spawn(move || {
                            AppEvent::op_event(
                                "yeniden adlandır",
                                repo.and_then(|r| branch_core::branches::rename(&r, &old2, &new)),
                            )
                        });
                    }
                },
            );
        });

        let v = self.clone();
        self.delete_btn
            .connect_clicked(move |_| match v.selected.borrow().clone() {
                Some(Selection::Local(name)) => delete_local(&v.ctx, name),
                Some(Selection::Remote(full)) => delete_remote(&v.ctx, full),
                _ => {}
            });

        let v = self.clone();
        self.merge_btn.connect_clicked(move |_| {
            let name = match v.selected.borrow().clone() {
                Some(Selection::Local(n)) | Some(Selection::Remote(n)) => n,
                _ => return,
            };
            let head = v.data.borrow().as_ref().and_then(|d| d.local.iter().find(|b| b.is_head).map(|b| b.name.clone()));
            let no_ff = v.no_ff_check.is_active();
            let ctx = v.ctx.clone();
            dialogs::confirm(
                ctx.parent().as_ref(),
                "Dalı birleştir",
                &format!("“{name}” dalı “{}” dalına birleştirilecek.", head.unwrap_or_else(|| "HEAD".into())),
                {
                    let ctx = ctx.clone();
                    move || {
                        let repo = ctx.repo_or_err();
                        ctx.spawn(move || {
                            use branch_core::merge::MergeOutcome::*;
                            match repo.and_then(|mut r| branch_core::merge::merge_branch(&mut r, &name, no_ff)) {
                                Ok(UpToDate) => AppEvent::Message { text: "zaten güncel — birleştirilecek bir şey yok".into(), refresh: false },
                                Ok(FastForwarded) => AppEvent::Message { text: format!("✓ {name} ileri sarıldı (fast-forward)"), refresh: true },
                                Ok(Prepared) => AppEvent::Message {
                                    text: "birleştirme hazırlandı — Değişiklikler sekmesinden tamamlayın".into(),
                                    refresh: true,
                                },
                                Err(e) => AppEvent::op_event("birleştir", Err(e)),
                            }
                        });
                    }
                },
            );
        });

        let ctx = self.ctx.clone();
        tag_new_btn.connect_clicked(move |_| {
            let ctx2 = ctx.clone();
            dialogs::input(
                ctx.parent().as_ref(),
                "Etiket ekle (HEAD)",
                "etiket adı, örn. v1.0.0",
                None,
                move |name| {
                    let repo = ctx2.repo_or_err();
                    ctx2.spawn(move || {
                        AppEvent::op_event(
                            "etiket ekle",
                            repo.and_then(|r| {
                                branch_core::branches::tag_create(&r, &name, None, None)
                            }),
                        )
                    });
                },
            );
        });

        let v = self.clone();
        self.tag_delete_btn.connect_clicked(move |_| {
            let Some(Selection::Tag(name)) = v.selected.borrow().clone() else {
                return;
            };
            let ctx = v.ctx.clone();
            dialogs::confirm_destructive(
                ctx.parent().as_ref(),
                "Etiketi sil",
                &format!(
                    "“{name}” etiketi yerel depodan silinecek. İşlem geçmişinden geri alınabilir."
                ),
                "Etiketi sil",
                {
                    let ctx = ctx.clone();
                    move || {
                        let repo = ctx.repo_or_err();
                        ctx.spawn(move || {
                            AppEvent::op_event(
                                "etiket sil",
                                repo.and_then(|r| branch_core::branches::tag_delete(&r, &name)),
                            )
                        });
                    }
                },
            );
        });
    }

    fn wire_extra(&self) {
        let v = self.clone();
        self.rebase_btn.connect_clicked(move |_| {
            let onto = match v.selected.borrow().clone() {
                Some(Selection::Local(n)) | Some(Selection::Remote(n)) => n,
                _ => return,
            };
            let head = v.data.borrow().as_ref().and_then(|d| d.local.iter().find(|b| b.is_head).map(|b| b.name.clone())).unwrap_or_else(|| "HEAD".into());
            let ctx = v.ctx.clone();
            let ctx2 = ctx.clone();
            dialogs::confirm(
                ctx.parent().as_ref(),
                "Rebase",
                &format!("“{head}” dalındaki commit'ler “{onto}” üzerine yeniden uygulanacak. Geçmiş yeniden yazılır; dal daha önce itildiyse zorla itme gerekir. Çakışmada çözüm aracı açılır, işlem geçmişinden geri alınabilir."),
                move || {
                    let repo = ctx2.repo_or_err();
                    let cfg = ctx2.cfg.borrow().clone();
                    ctx2.spawn(move || {
                        use branch_core::rebase::RebaseOutcome::*;
                        match repo.and_then(|r| branch_core::rebase::start(&r, &cfg, &onto)) {
                            Ok(UpToDate) => AppEvent::Message { text: "zaten güncel — rebase gerekmedi".into(), refresh: false },
                            Ok(Done(n)) => AppEvent::Message { text: format!("✓ rebase: {n} commit yeniden uygulandı"), refresh: true },
                            Err(e) => AppEvent::op_event("rebase", Err(e)),
                        }
                    });
                },
            );
        });
        let v = self.clone();
        self.tag_push_btn.connect_clicked(move |_| {
            let Some(Selection::Tag(tag)) = v.selected.borrow().clone() else {
                return;
            };
            let ctx = v.ctx.clone();
            let repo = ctx.repo_or_err();
            ctx.spawn(move || {
                let r = repo.and_then(|mut r| {
                    let remote = branch_core::repo::summary(&r)?.remote_name.ok_or_else(|| {
                        branch_core::BranchError::msg("uzak adres yok — önce yayınlayın")
                    })?;
                    branch_core::sync::push_tags(&mut r, &remote, std::slice::from_ref(&tag))
                });
                AppEvent::op_event("etiket itme", r)
            });
        });
    }

    fn set_selection(&self, sel: Option<Selection>) {
        *self.selected.borrow_mut() = sel.clone();
        let is_local = matches!(sel, Some(Selection::Local(_)));
        let is_branch = matches!(sel, Some(Selection::Local(_)) | Some(Selection::Remote(_)));
        self.checkout_btn.set_sensitive(is_branch);
        self.rename_btn.set_sensitive(is_local);
        self.delete_btn.set_sensitive(is_branch);
        self.merge_btn.set_sensitive(is_branch);
        self.rebase_btn.set_sensitive(is_branch);
        self.tag_push_btn
            .set_sensitive(matches!(sel, Some(Selection::Tag(_))));
        self.tag_delete_btn
            .set_sensitive(matches!(sel, Some(Selection::Tag(_))));
    }

    pub fn clear(&self) {
        *self.data.borrow_mut() = None;
        self.set_selection(None);
        clear_list(&self.local_list);
        clear_list(&self.remote_list);
        clear_list(&self.tag_list);
    }

    pub fn show(&self, list: &BranchList) {
        *self.data.borrow_mut() = Some(list.clone());
        self.set_selection(None);
        clear_list(&self.local_list);
        clear_list(&self.remote_list);
        clear_list(&self.tag_list);
        for b in &list.local {
            self.local_list.append(&branch_row(b));
        }
        for b in &list.remote {
            self.remote_list.append(&branch_row(b));
        }
        for t in &list.tags {
            self.tag_list.append(&tag_row(t));
        }
        for (l, empty, text) in [
            (&self.local_list, list.local.is_empty(), "Yerel dal yok"),
            (
                &self.remote_list,
                list.remote.is_empty(),
                "Uzak dal yok — Getir (fetch) ya da Yayınla",
            ),
            (&self.tag_list, list.tags.is_empty(), "Etiket yok"),
        ] {
            if empty {
                let row = ListBoxRow::builder()
                    .selectable(false)
                    .activatable(false)
                    .build();
                row.set_child(Some(&crate::ui::app::placeholder_label(text)));
                l.append(&row);
            }
        }
    }
}

fn delete_local(ctx: &SharedCtx, name: String) {
    let ctx2 = ctx.clone();
    dialogs::confirm_destructive(
        ctx.parent().as_ref(),
        "Dalı sil",
        &format!("“{name}” yerel dalı silinecek. İşlem geçmişinden geri alınabilir."),
        "Dalı sil",
        move || {
            let repo = ctx2.repo_or_err();
            let ctx3 = ctx2.clone();
            let n = name.clone();
            ctx2.run_bg(
                move || repo.and_then(|r| branch_core::branches::delete_local(&r, &n, false)).map_err(UiError::from),
                move |r| match r {
                    Ok(()) => ctx3.emit(AppEvent::Message { text: format!("✓ {name} silindi"), refresh: true }),
                    Err(e) if e.msg.contains("birleştirilmemiş") => {
                        let ctx4 = ctx3.clone();
                        dialogs::confirm_destructive(
                            ctx3.parent().as_ref(),
                            "Birleştirilmemiş dal",
                            &format!("“{name}” dalında başka hiçbir dalda olmayan commit'ler var. Yine de zorla silinsin mi?"),
                            "Zorla sil",
                            move || {
                                let repo = ctx4.repo_or_err();
                                ctx4.spawn(move || AppEvent::op_event("dal sil", repo.and_then(|r| branch_core::branches::delete_local(&r, &name, true))));
                            },
                        );
                    }
                    Err(e) => dialogs::show_error(&ctx3, &e, None),
                },
            );
        },
    );
}

fn delete_remote(ctx: &SharedCtx, full: String) {
    let Some((remote, branch)) = full
        .split_once('/')
        .map(|(a, b)| (a.to_string(), b.to_string()))
    else {
        return;
    };
    let ctx2 = ctx.clone();
    dialogs::confirm_destructive(
        ctx.parent().as_ref(),
        "Uzak dalı sil",
        &format!(
            "“{branch}” dalı “{remote}” sunucusundan kalıcı olarak silinecek. Bu işlem uygulama içinden geri alınamaz ve diğer kişileri etkiler."
        ),
        "Uzaktan sil",
        move || {
            let repo = ctx2.repo_or_err();
            ctx2.spawn(move || {
                AppEvent::op_event(
                    "uzak dal sil",
                    repo.and_then(|mut r| {
                        branch_core::sync::delete_remote_branch(&mut r, &remote, &branch)
                    }),
                )
            });
        },
    );
}

fn section(title: &str, list: &ListBox) -> GtkBox {
    let sec = GtkBox::new(Orientation::Vertical, 2);
    sec.append(
        &Label::builder()
            .label(title)
            .xalign(0.0)
            .css_classes(["section-title"])
            .build(),
    );
    sec.append(list);
    sec
}

fn branch_row(b: &BranchInfo) -> ListBoxRow {
    let row = ListBoxRow::builder()
        .selectable(true)
        .activatable(false)
        .build();
    let box_ = GtkBox::new(Orientation::Vertical, 1);
    set_margins(&box_, 4);

    let top = GtkBox::new(Orientation::Horizontal, 8);
    let name = Label::builder()
        .label(&b.name)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk4::pango::EllipsizeMode::End)
        .build();
    if b.is_head {
        name.add_css_class("branch-head");
        top.append(
            &Label::builder()
                .label("●")
                .css_classes(["head-dot"])
                .tooltip_text("mevcut dal")
                .build(),
        );
    }
    top.append(&name);
    if b.ahead > 0 || b.behind > 0 {
        top.append(
            &Label::builder()
                .label(format!("↑{} ↓{}", b.ahead, b.behind))
                .css_classes(["ref-badge", "ref-local"])
                .build(),
        );
    }

    let mut meta = String::new();
    if let Some(up) = &b.upstream {
        meta.push_str(&format!("→ {up} · "));
    }
    meta.push_str(&b.short);
    meta.push_str(&format!(" · {}", rel_time(b.time)));
    if !b.subject.is_empty() {
        meta.push_str(&format!(" · {}", b.subject));
    }
    box_.append(&top);
    box_.append(
        &Label::builder()
            .label(meta)
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build(),
    );
    row.set_child(Some(&box_));
    row
}

fn tag_row(t: &TagInfo) -> ListBoxRow {
    let row = ListBoxRow::builder()
        .selectable(true)
        .activatable(false)
        .build();
    let box_ = GtkBox::new(Orientation::Horizontal, 8);
    set_margins(&box_, 4);
    box_.append(
        &Label::builder()
            .label(format!("🏷 {}", t.name))
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build(),
    );
    box_.append(
        &Label::builder()
            .label(format!("{} · {}", t.short, rel_time(t.time)))
            .css_classes(["dim-label", "caption"])
            .build(),
    );
    row.set_child(Some(&box_));
    row
}
