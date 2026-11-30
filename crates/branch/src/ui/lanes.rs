//! Sanal Dallar (kulvarlar) — GitButler tarzı paralel çalışma panosu.
//!
//! Çalışma dizinindeki değişiklikler dosya bazında kulvarlara atanır.
//! Dosyalar kulvarlar arasında sürükle-bırak ile taşınır; glob kuralları yeni
//! değişiklikleri otomatik yönlendirir. "Commit" bir kulvarın dosyalarını
//! hedef dalına tek commit olarak yazar, diğer değişiklikler yerinde kalır.

use crate::ui::app::{AppEvent, SharedCtx, UiError, attach, attached, boxed, set_margins};
use crate::ui::changes::{drag_source_for_paths, kind_badge, paths_from_drop};
use crate::ui::dialogs;
use branch_core::diff::ChangeKind;
use branch_core::lanes::{self, LaneState, VLane};
use branch_core::status::{FileEntry, RepoStatus};
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, Entry, Label, ListBox, Orientation, ScrolledWindow};
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Clone)]
pub struct LanesView {
    ctx: SharedCtx,
    root: GtkBox,
    board: GtkBox,
    info: Label,
}

impl LanesView {
    pub fn new(ctx: &SharedCtx) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 6);

        let bar = GtkBox::new(Orientation::Horizontal, 6);
        let add_btn = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::ADD,
                "Yeni sanal dal…",
            ))
            .css_classes(["suggested-action"])
            .build();
        let rules_btn = Button::builder()
            .child(&crate::ui::icons::label_box(
                crate::ui::icons::SETTINGS,
                "Otomatik yönlendirme kuralları…",
            ))
            .build();
        let info = Label::builder()
            .label("Değişiklikleri sütunlar arasında sürükleyerek dallara ayırın.")
            .xalign(0.0)
            .wrap(true)
            .margin_bottom(4)
            .css_classes(["dim-label", "caption"])
            .build();
        bar.append(&add_btn);
        bar.append(&rules_btn);
        root.append(&bar);
        root.append(&info);

        let board = GtkBox::new(Orientation::Horizontal, 10);
        let scroll = ScrolledWindow::builder()
            .child(&board)
            .vexpand(true)
            .hexpand(true)
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        root.append(&scroll);

        let view = LanesView {
            ctx: ctx.clone(),
            root,
            board,
            info,
        };
        let v = view.clone();
        add_btn.connect_clicked(move |_| v.add_lane_dialog());
        let v = view.clone();
        rules_btn.connect_clicked(move |_| v.rules_dialog());
        view
    }

    pub fn widget(&self) -> &GtkBox {
        &self.root
    }

    pub fn clear(&self) {
        while let Some(c) = self.board.first_child() {
            self.board.remove(&c);
        }
        self.board
            .append(&crate::ui::app::placeholder_label("Bir depo seçin"));
    }

    /// Durum geldi: kulvar durumunu yükle, eskimiş yolları buda, kuralları uygula, çiz.
    pub fn show_status(&self, st: &RepoStatus) {
        let Some(Ok(repo)) = self.ctx.repo() else {
            return self.clear();
        };
        let mut state = lanes::load(&repo);

        // Kulvarlarda yalnız aşamalanmamış (çalışma dizini) değişiklikler yaşar.
        let changed: Vec<FileEntry> = st
            .entries
            .iter()
            .filter(|e| e.workdir && e.kind != ChangeKind::Conflicted)
            .cloned()
            .collect();
        let changed_set: HashSet<&str> = changed.iter().map(|e| e.path.as_str()).collect();

        let mut dirty = false;
        for lane in &mut state.lanes {
            let before = lane.paths.len();
            lane.paths.retain(|p| changed_set.contains(p.as_str()));
            dirty |= before != lane.paths.len();
        }
        // Kural tabanlı otomatik yönlendirme: atanmamış yeni değişiklikler.
        let assigned: HashSet<String> = state
            .lanes
            .iter()
            .flat_map(|l| l.paths.iter().cloned())
            .collect();
        for e in &changed {
            if assigned.contains(&e.path) {
                continue;
            }
            if let Some(lane_id) = lanes::auto_assign_target(&state, &e.path)
                && let Some(l) = state.lanes.iter_mut().find(|l| l.id == lane_id)
            {
                l.paths.push(e.path.clone());
                dirty = true;
            }
        }
        if dirty {
            let _ = lanes::save(&repo, &state);
        }

        let staged_n = st.entries.iter().filter(|e| e.staged).count();
        self.info.set_text(&if st.in_merge {
            "Birleştirme sürerken sanal dallara commit yapılamaz.".to_string()
        } else if staged_n > 0 {
            format!("{staged_n} aşamalanmış dosya var. Sanal dal commit'leri yalnız aşamalanmamış değişikliklerle çalışır; önce Değişiklikler sekmesinden “Tümünü çıkar”ı kullanın.")
        } else {
            "Değişiklikleri sütunlar arasında sürükleyerek dallara ayırın. Her sütun kendi dalına commit edilir.".to_string()
        });

        self.render(&state, &changed, st.branch.as_deref());
    }

    fn render(&self, state: &LaneState, changed: &[FileEntry], current_branch: Option<&str>) {
        while let Some(c) = self.board.first_child() {
            self.board.remove(&c);
        }
        let assigned: HashSet<&str> = state
            .lanes
            .iter()
            .flat_map(|l| l.paths.iter().map(|s| s.as_str()))
            .collect();
        let unassigned: Vec<&FileEntry> = changed
            .iter()
            .filter(|e| !assigned.contains(e.path.as_str()))
            .collect();
        self.board
            .append(&self.column(None, &unassigned, current_branch));
        for lane in &state.lanes {
            let files: Vec<&FileEntry> = lane
                .paths
                .iter()
                .filter_map(|p| changed.iter().find(|e| &e.path == p))
                .collect();
            self.board
                .append(&self.column(Some(lane), &files, current_branch));
        }
        if state.lanes.is_empty() {
            let hint = GtkBox::new(Orientation::Vertical, 8);
            hint.set_valign(gtk4::Align::Center);
            hint.append(&crate::ui::app::placeholder_label(
                "Henüz sanal dal yok.\n“Yeni sanal dal” ile bir kulvar oluşturun, ardından dosyaları buraya sürükleyin.",
            ));
            self.board.append(&hint);
        }
    }

    fn column(
        &self,
        lane: Option<&VLane>,
        files: &[&FileEntry],
        current_branch: Option<&str>,
    ) -> GtkBox {
        let col = GtkBox::new(Orientation::Vertical, 6);
        col.add_css_class("lane-column");
        col.set_width_request(300);
        if let Some(l) = lane {
            col.add_css_class(&format!("lane-c{}", l.color % 8));
        } else {
            col.add_css_class("lane-unassigned");
        }

        // Başlık.
        let head = GtkBox::new(Orientation::Horizontal, 6);
        head.add_css_class("lane-header");
        let titles = GtkBox::new(Orientation::Vertical, 0);
        titles.set_hexpand(true);
        let (title, subtitle) = match lane {
            Some(l) => (
                l.name.clone(),
                if Some(l.target_branch.as_str()) == current_branch {
                    format!("→ {} (mevcut dal)", l.target_branch)
                } else {
                    format!("→ {}", l.target_branch)
                },
            ),
            None => (
                "Atanmamış değişiklikler".to_string(),
                format!("{} dosya · mevcut dalda kalır", files.len()),
            ),
        };
        titles.append(
            &Label::builder()
                .label(&title)
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .css_classes(["lane-title"])
                .build(),
        );
        titles.append(
            &Label::builder()
                .label(&subtitle)
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        head.append(&titles);
        if let Some(l) = lane {
            let rename = Button::builder()
                .icon_name(crate::ui::icons::EDIT)
                .tooltip_text("Yeniden adlandır")
                .css_classes(["flat"])
                .build();
            let remove = Button::builder()
                .icon_name(crate::ui::icons::DELETE)
                .tooltip_text("Sanal dalı kaldır")
                .css_classes(["flat"])
                .build();
            let (v, id, name) = (self.clone(), l.id.clone(), l.name.clone());
            rename.connect_clicked(move |_| {
                let (v2, id2) = (v.clone(), id.clone());
                dialogs::input(
                    v.ctx.parent().as_ref(),
                    "Sanal dalı yeniden adlandır",
                    "ad",
                    Some(&name),
                    move |n| {
                        v2.mutate(|repo, st| lanes::rename_lane(repo, st, &id2, &n));
                    },
                );
            });
            let (v, id, name) = (self.clone(), l.id.clone(), l.name.clone());
            remove.connect_clicked(move |_| {
                let (v2, id2) = (v.clone(), id.clone());
                dialogs::confirm(
                    v.ctx.parent().as_ref(),
                    "Sanal dalı kaldır",
                    &format!("“{name}” kulvarı ve kuralları kaldırılacak. Dosyalar silinmez, “Atanmamış” sütununa döner. Gerçek dal korunur."),
                    move || v2.mutate(|repo, st| lanes::remove_lane(repo, st, &id2)),
                );
            });
            head.append(&rename);
            head.append(&remove);
        }
        col.append(&head);

        // Dosyalar (sanallaştırılmış liste: büyük sütunlarda da akıcı).
        col.append(&lane_file_list(files));

        // Tüm sütunu sürükle (çoklu dosya).
        if !files.is_empty() {
            let grip = crate::ui::icons::label_box(
                crate::ui::icons::GRIP,
                &format!("{} dosyanın tümünü sürükle", files.len()),
            );
            grip.add_css_class("dim-label");
            grip.add_css_class("caption");
            grip.add_css_class("drag-grip");
            drag_source_for_paths(&grip, files.iter().map(|e| e.path.clone()).collect());
            col.append(&grip);
        }

        // Commit kutusu.
        if let Some(l) = lane {
            let msg = Entry::builder().placeholder_text("commit mesajı").build();
            let btn = Button::builder()
                .child(&crate::ui::icons::label_box(
                    crate::ui::icons::COMMIT,
                    &format!("“{}” dalına commit", l.target_branch),
                ))
                .css_classes(["suggested-action"])
                .sensitive(!files.is_empty())
                .build();
            let (v, id, target) = (self.clone(), l.id.clone(), l.target_branch.clone());
            let msg2 = msg.clone();
            let commit = move || {
                let text = msg2.text().trim().to_string();
                if text.is_empty() {
                    msg2.add_css_class("error");
                    v.ctx.say("commit mesajı boş olamaz");
                    return;
                }
                let repo = v.ctx.repo_or_err();
                let cfg = v.ctx.cfg.borrow().clone();
                let (ctx, id, target) = (v.ctx.clone(), id.clone(), target.clone());
                v.ctx.run_bg(
                    move || {
                        repo.and_then(|mut r| {
                            let mut st = lanes::load(&r);
                            lanes::apply_lane(&mut r, &cfg, &mut st, &id, &text)
                        })
                        .map_err(UiError::from)
                    },
                    move |r| match r {
                        Ok(_) => ctx.emit(AppEvent::Message {
                            text: format!("✓ sanal dal “{target}” dalına commit edildi"),
                            refresh: true,
                        }),
                        Err(e) => dialogs::show_error(&ctx, &e, None),
                    },
                );
            };
            let c1 = commit.clone();
            msg.connect_activate(move |_| c1());
            btn.connect_clicked(move |_| commit());
            col.append(&msg);
            col.append(&btn);
        }

        // Bırakma hedefi: dosyaları bu sütuna taşı.
        let drop = gtk4::DropTarget::new(
            glib::Type::STRING,
            gtk4::gdk::DragAction::MOVE | gtk4::gdk::DragAction::COPY,
        );
        let colw = col.clone();
        drop.connect_enter(move |_, _, _| {
            colw.add_css_class("drop-hover");
            gtk4::gdk::DragAction::MOVE
        });
        let colw = col.clone();
        drop.connect_leave(move |_| colw.remove_css_class("drop-hover"));
        let (v, lane_id, colw) = (self.clone(), lane.map(|l| l.id.clone()), col.clone());
        drop.connect_drop(move |_, value, _, _| {
            colw.remove_css_class("drop-hover");
            let paths = paths_from_drop(value);
            if paths.is_empty() {
                return false;
            }
            let lane_id = lane_id.clone();
            v.mutate(move |repo, st| match &lane_id {
                Some(id) => lanes::assign(repo, st, id, &paths),
                None => paths.iter().try_for_each(|p| lanes::unassign(repo, st, p)),
            });
            true
        });
        col.add_controller(drop);
        col
    }

    /// Kulvar durumunu değiştir, kaydet ve yenile.
    fn mutate(&self, f: impl FnOnce(&git2::Repository, &mut LaneState) -> branch_core::Result<()>) {
        let repo = match self.ctx.repo_or_err() {
            Ok(r) => r,
            Err(e) => return dialogs::show_error(&self.ctx, &e.into(), None),
        };
        let mut st = lanes::load(&repo);
        match f(&repo, &mut st) {
            Ok(()) => self.ctx.emit(AppEvent::RefreshAll),
            Err(e) => dialogs::show_error(&self.ctx, &e.into(), None),
        }
    }

    fn add_lane_dialog(&self) {
        if self.ctx.repo_path.borrow().is_none() {
            return self.ctx.say("önce bir depo seçin");
        }
        let dlg = dialogs::base_dialog(self.ctx.parent().as_ref(), "Yeni sanal dal", 420, 0);
        let name = Entry::builder()
            .placeholder_text("ad, örn. giriş-ekranı")
            .activates_default(true)
            .build();
        let target = Entry::builder()
            .placeholder_text("hedef dal (boş = ada göre yeni dal)")
            .build();
        let c = dlg.content_area();
        c.append(&Label::builder().label("Sanal dal adı").xalign(0.0).build());
        c.append(&name);
        c.append(
            &Label::builder()
                .label("Commit'lerin yazılacağı gerçek dal")
                .xalign(0.0)
                .build(),
        );
        c.append(&target);
        c.append(&Label::builder()
            .label("Hedef dal yoksa ilk commit'te mevcut commit'ten oluşturulur. Mevcut dalı da seçebilirsiniz.")
            .wrap(true)
            .xalign(0.0)
            .max_width_chars(50)
            .css_classes(["dim-label"])
            .build());
        dlg.add_button("Vazgeç", gtk4::ResponseType::Cancel);
        dlg.add_button("Oluştur", gtk4::ResponseType::Ok)
            .add_css_class("suggested-action");
        dlg.set_default_response(gtk4::ResponseType::Ok);
        let v = self.clone();
        dlg.connect_response(move |dlg, resp| {
            if resp == gtk4::ResponseType::Ok {
                let n = name.text().trim().to_string();
                if n.is_empty() {
                    name.add_css_class("error");
                    return;
                }
                let t = target.text().trim().to_string();
                let t = if t.is_empty() { sanitize_branch(&n) } else { t };
                v.mutate(move |repo, st| lanes::add_lane(repo, st, &n, Some(&t)).map(|_| ()));
            }
            dlg.close();
        });
        dlg.present();
    }

    fn rules_dialog(&self) {
        let repo = match self.ctx.repo_or_err() {
            Ok(r) => r,
            Err(e) => return dialogs::show_error(&self.ctx, &e.into(), None),
        };
        let state = lanes::load(&repo);
        let dlg = dialogs::base_dialog(
            self.ctx.parent().as_ref(),
            "Otomatik yönlendirme kuralları",
            520,
            440,
        );
        let c = dlg.content_area();
        c.append(&Label::builder()
            .label("Yeni değişen bir dosya ilk eşleşen kuralın sanal dalına otomatik atanır. Glob örnekleri: src/ui/**, *.md, docs/*")
            .wrap(true)
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build());

        let list = ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk4::SelectionMode::None);
        if state.rules.is_empty() {
            list.append(&crate::ui::app::placeholder_label("Kural yok"));
        }
        for (i, r) in state.rules.iter().enumerate() {
            let lane_name = state
                .lanes
                .iter()
                .find(|l| l.id == r.lane_id)
                .map(|l| l.name.clone())
                .unwrap_or_else(|| "?".into());
            let row = GtkBox::new(Orientation::Horizontal, 6);
            set_margins(&row, 4);
            row.append(
                &Label::builder()
                    .label(format!("{}  →  {}", r.pattern, lane_name))
                    .xalign(0.0)
                    .hexpand(true)
                    .css_classes(["monospace"])
                    .build(),
            );
            let del = Button::builder()
                .icon_name(crate::ui::icons::DELETE)
                .css_classes(["flat"])
                .tooltip_text("Kuralı sil")
                .build();
            let (v, dlg2) = (self.clone(), dlg.clone());
            del.connect_clicked(move |_| {
                v.mutate(move |repo, st| lanes::remove_rule(repo, st, i));
                dlg2.close();
                v.rules_dialog();
            });
            row.append(&del);
            list.append(&row);
        }
        c.append(&ScrolledWindow::builder().child(&list).vexpand(true).build());

        if state.lanes.is_empty() {
            c.append(
                &Label::builder()
                    .label("Kural eklemek için önce bir sanal dal oluşturun.")
                    .xalign(0.0)
                    .build(),
            );
        } else {
            let add_row = GtkBox::new(Orientation::Horizontal, 6);
            let pattern = Entry::builder()
                .placeholder_text("glob deseni")
                .hexpand(true)
                .build();
            let names: Vec<&str> = state.lanes.iter().map(|l| l.name.as_str()).collect();
            let lane_dd = gtk4::DropDown::from_strings(&names);
            let add = Button::builder()
                .label("Kural ekle")
                .css_classes(["suggested-action"])
                .build();
            add_row.append(&pattern);
            add_row.append(&lane_dd);
            add_row.append(&add);
            c.append(&add_row);
            let ids: Vec<String> = state.lanes.iter().map(|l| l.id.clone()).collect();
            let (v, dlg2) = (self.clone(), dlg.clone());
            add.connect_clicked(move |_| {
                let p = pattern.text().trim().to_string();
                let Some(id) = ids.get(lane_dd.selected() as usize).cloned() else {
                    return;
                };
                if p.is_empty() {
                    pattern.add_css_class("error");
                    return;
                }
                v.mutate(move |repo, st| lanes::add_rule(repo, st, &p, &id));
                dlg2.close();
                v.rules_dialog();
            });
        }
        dlg.add_button("Kapat", gtk4::ResponseType::Close);
        dlg.connect_response(|d, _| d.close());
        dlg.present();
    }
}

/// Serbest metni geçerli bir dal adına çevirir.
fn sanitize_branch(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '/' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let s = s
        .trim_matches(|c| c == '-' || c == '.' || c == '/')
        .to_string();
    if s.is_empty() { "sanal-dal".into() } else { s }
}

struct LaneRow {
    badge: Label,
    name: Label,
    dir: Label,
    add: Label,
    del: Label,
    entry: std::cell::RefCell<Option<FileEntry>>,
    pos: std::cell::Cell<u32>,
}

/// Sütun dosya listesi: `GtkListView` + çoklu seçim; seçili satırlar birlikte sürüklenir.
fn lane_file_list(files: &[&FileEntry]) -> gtk4::Widget {
    if files.is_empty() {
        let b = GtkBox::new(Orientation::Vertical, 0);
        b.add_css_class("card");
        b.set_vexpand(true);
        b.append(
            &Label::builder()
                .label("Dosyaları buraya sürükleyin")
                .vexpand(true)
                .css_classes(["dim-label"])
                .build(),
        );
        return b.upcast();
    }
    let store = gtk4::gio::ListStore::new::<glib::BoxedAnyObject>();
    let objs: Vec<glib::Object> = files
        .iter()
        .map(|e| glib::BoxedAnyObject::new((*e).clone()).upcast())
        .collect();
    store.extend_from_slice(&objs);
    let selection = gtk4::MultiSelection::new(Some(store.clone()));
    let factory = gtk4::SignalListItemFactory::new();
    let sel = selection.clone();
    factory.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
            return;
        };
        let row = GtkBox::new(Orientation::Horizontal, 6);
        let badge = kind_badge(ChangeKind::Modified);
        let name = Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .width_chars(8)
            .ellipsize(gtk4::pango::EllipsizeMode::Middle)
            .css_classes(["file-path"])
            .build();
        let dir = Label::builder()
            .xalign(1.0)
            .max_width_chars(22)
            .ellipsize(gtk4::pango::EllipsizeMode::Start)
            .css_classes(["dim-label", "caption"])
            .build();
        let add = Label::builder().css_classes(["stat-add"]).build();
        let del = Label::builder().css_classes(["stat-del"]).build();
        for w in [
            badge.upcast_ref::<gtk4::Widget>(),
            name.upcast_ref(),
            dir.upcast_ref(),
            add.upcast_ref(),
            del.upcast_ref(),
        ] {
            row.append(w);
        }
        let w = Rc::new(LaneRow {
            badge,
            name,
            dir,
            add,
            del,
            entry: Default::default(),
            pos: Default::default(),
        });
        let src = gtk4::DragSource::new();
        src.set_actions(gtk4::gdk::DragAction::MOVE | gtk4::gdk::DragAction::COPY);
        let (w2, sel2, store2) = (w.clone(), sel.clone(), store.clone());
        src.connect_prepare(move |_, _, _| {
            let e = w2.entry.borrow().clone()?;
            let paths: Vec<String> = if sel2.is_selected(w2.pos.get()) {
                let bits = sel2.selection();
                (0..bits.size())
                    .filter_map(|i| store2.item(bits.nth(i as u32)))
                    .filter_map(|o| boxed::<FileEntry>(&o).map(|e| e.path))
                    .collect()
            } else {
                vec![e.path]
            };
            Some(gtk4::gdk::ContentProvider::for_value(
                &paths.join("\n").to_value(),
            ))
        });
        row.add_controller(src);
        attach(&row, w);
        item.set_child(Some(&row));
    });
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
            return;
        };
        let (Some(row), Some(obj)) = (item.child(), item.item()) else {
            return;
        };
        let (Some(w), Some(e)) = (attached::<LaneRow>(&row), boxed::<FileEntry>(&obj)) else {
            return;
        };
        w.pos.set(item.position());
        crate::ui::changes::set_badge_pub(&w.badge, e.kind);
        let (file, parent) = match e.path.rsplit_once('/') {
            Some((d, f)) => (f.to_string(), d.to_string()),
            None => (e.path.clone(), String::new()),
        };
        w.name.set_text(&file);
        w.name.set_tooltip_text(Some(&e.path));
        w.dir.set_text(&parent);
        let show = e.workdir_plus + e.workdir_minus > 0;
        w.add.set_visible(show);
        w.del.set_visible(show);
        w.add.set_text(&format!("+{}", e.workdir_plus));
        w.del.set_text(&format!("−{}", e.workdir_minus));
        *w.entry.borrow_mut() = Some(e);
    });
    let view = gtk4::ListView::new(Some(selection), Some(factory));
    view.add_css_class("rich-list");
    ScrolledWindow::builder()
        .child(&view)
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .build()
        .upcast()
}
