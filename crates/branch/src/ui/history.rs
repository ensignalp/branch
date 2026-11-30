//! Geçmiş görünümü: commit grafiği + sanallaştırılmış commit listesi + detay.
//!
//! - Liste `GtkListView`'dur; kaydırdıkça 400'er commit daha yüklenir.
//! - Arama: mesaj, yazar, e-posta ya da SHA öneki (arka planda, gecikmeli).
//! - Dosya geçmişi: Değişiklikler'deki "Dosya geçmişi" bu kipi açar.
//! - Her satır bir bırakma hedefidir: sürüklenen dosyalar o commit'e katılır.

use crate::ui::app::{
    AppEvent, HistoryData, SharedCtx, UiError, attach, attached, boxed, rel_time,
};
use crate::ui::changes::paths_from_drop;
use crate::ui::dialogs;
use crate::ui::diff_view::DiffView;
use crate::ui::icons::{self as ic};
use branch_core::history::{CommitInfo, GraphRow};
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, DrawingArea, Label, Orientation, Paned, ScrolledWindow};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Kulvar renk paleti (graf hatları ve noktalar) — logo paletiyle uyumlu.
pub const LANE_COLORS: [(f64, f64, f64); 8] = [
    (0.20, 0.51, 0.96),
    (0.96, 0.55, 0.13),
    (0.18, 0.69, 0.42),
    (0.80, 0.33, 0.78),
    (0.93, 0.27, 0.33),
    (0.12, 0.70, 0.76),
    (0.85, 0.72, 0.15),
    (0.55, 0.58, 0.66),
];

const ROW_H: i32 = 38;
const LANE_SP: i32 = 14;
const X0: i32 = 12;
const DOT_R: f64 = 4.5;
pub const PAGE: usize = 400;

#[derive(Clone, Debug, PartialEq)]
enum Mode {
    Normal,
    Search(String),
    File(String),
}

#[derive(Clone)]
struct HRow {
    commit: CommitInfo,
    graph: Option<GraphRow>,
    labels: Vec<String>,
    is_head: bool,
    lanes: usize,
}

struct RowW {
    area: DrawingArea,
    badges: GtkBox,
    summary: Label,
    meta: Label,
    data: Rc<RefCell<Option<HRow>>>,
}

#[derive(Clone)]
pub struct HistoryView {
    ctx: SharedCtx,
    root: Paned,
    search: gtk4::SearchEntry,
    mode_chip: GtkBox,
    mode_label: Label,
    store: gtk4::gio::ListStore,
    selection: gtk4::SingleSelection,
    list_stack: gtk4::Stack,
    empty_label: Label,
    detail_title: Label,
    detail_meta: Label,
    detail_body: Label,
    detail_actions: GtkBox,
    files: DiffView,
    mode: Rc<RefCell<Mode>>,
    graph: Rc<RefCell<Vec<GraphRow>>>,
    limit: Rc<Cell<usize>>,
    exhausted: Rc<Cell<bool>>,
    loading: Rc<Cell<bool>>,
    generation: Rc<Cell<u64>>,
    selected: Rc<RefCell<Option<String>>>,
    debounce: Rc<RefCell<Option<glib::SourceId>>>,
}

impl HistoryView {
    pub fn new(ctx: &SharedCtx) -> Self {
        let root = Paned::new(Orientation::Horizontal);
        root.set_shrink_start_child(false);
        root.set_shrink_end_child(false);
        root.set_position(500);
        root.set_hexpand(true);
        root.set_vexpand(true);

        // --- Sol: arama + liste ---
        let left = GtkBox::new(Orientation::Vertical, 6);
        left.set_margin_end(10);
        let search = gtk4::SearchEntry::builder()
            .placeholder_text("Mesaj, yazar ya da SHA ara…")
            .build();
        left.append(&search);
        let mode_chip = GtkBox::new(Orientation::Horizontal, 4);
        mode_chip.add_css_class("chip");
        mode_chip.add_css_class("accent");
        mode_chip.set_halign(gtk4::Align::Start);
        let mode_label = Label::new(None);
        let clear_mode = ic::icon_button(ic::CLOSE, "Tüm geçmişe dön");
        mode_chip.append(&gtk4::Image::from_icon_name(ic::FILE_HISTORY));
        mode_chip.append(&mode_label);
        mode_chip.append(&clear_mode);
        mode_chip.set_visible(false);
        left.append(&mode_chip);

        let store = gtk4::gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk4::SingleSelection::new(Some(store.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let view = gtk4::ListView::new(Some(selection.clone()), None::<gtk4::ListItemFactory>);
        view.add_css_class("rich-list");
        let scroll = ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let empty_label = Label::builder()
            .wrap(true)
            .justify(gtk4::Justification::Center)
            .vexpand(true)
            .css_classes(["dim-label"])
            .build();
        let empty_box = GtkBox::new(Orientation::Vertical, 0);
        empty_box.add_css_class("card");
        empty_box.append(&empty_label);
        let list_stack = gtk4::Stack::new();
        list_stack.add_named(&scroll, Some("list"));
        list_stack.add_named(&empty_box, Some("empty"));
        list_stack.set_vexpand(true);
        left.append(&list_stack);
        left.append(
            &Label::builder()
                .label("Dosyaları bir commit'in üzerine bırakarak o commit'e ekleyebilirsiniz")
                .xalign(0.0)
                .wrap(true)
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        root.set_start_child(Some(&left));

        // --- Sağ: detay ---
        let detail = GtkBox::new(Orientation::Vertical, 6);
        detail.set_margin_start(10);
        let detail_title = Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .css_classes(["title-4"])
            .build();
        let detail_meta = Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .css_classes(["dim-label"])
            .build();
        let detail_body = Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .visible(false)
            .build();
        let detail_actions = GtkBox::new(Orientation::Horizontal, 6);
        detail_actions.set_visible(false);
        let files = DiffView::new(ctx);
        files.show_empty(
            ic::HISTORY,
            "Bir commit seçin",
            "Commit'in değiştirdiği dosyalar burada görünür.",
        );
        detail.append(&detail_title);
        detail.append(&detail_meta);
        detail.append(&detail_body);
        detail.append(&detail_actions);
        detail.append(files.widget());
        root.set_end_child(Some(&detail));

        let v = HistoryView {
            ctx: ctx.clone(),
            root,
            search: search.clone(),
            mode_chip,
            mode_label,
            store,
            selection: selection.clone(),
            list_stack,
            empty_label,
            detail_title,
            detail_meta,
            detail_body,
            detail_actions,
            files,
            mode: Rc::new(RefCell::new(Mode::Normal)),
            graph: Rc::new(RefCell::new(Vec::new())),
            limit: Rc::new(Cell::new(PAGE)),
            exhausted: Rc::new(Cell::new(false)),
            loading: Rc::new(Cell::new(false)),
            generation: Rc::new(Cell::new(0)),
            selected: Rc::new(RefCell::new(None)),
            debounce: Rc::new(RefCell::new(None)),
        };
        view.set_factory(Some(&v.factory()));
        v.build_actions();

        let v2 = v.clone();
        selection.connect_selection_changed(move |sel, _, _| {
            if let Some(obj) = sel.selected_item()
                && let Some(r) = boxed::<HRow>(&obj)
            {
                v2.show_detail(&r.commit);
            }
        });
        // Sona yaklaşınca sonraki sayfa.
        let v2 = v.clone();
        scroll.connect_edge_reached(move |_, pos| {
            if pos == gtk4::PositionType::Bottom {
                v2.load_more();
            }
        });
        // Gecikmeli arama.
        let v2 = v.clone();
        search.connect_search_changed(move |e| {
            let q = e.text().trim().to_string();
            if let Some(id) = v2.debounce.borrow_mut().take() {
                id.remove();
            }
            let v3 = v2.clone();
            let id =
                glib::timeout_add_local_once(std::time::Duration::from_millis(280), move || {
                    v3.debounce.borrow_mut().take();
                    *v3.mode.borrow_mut() = if q.is_empty() {
                        Mode::Normal
                    } else {
                        Mode::Search(q)
                    };
                    v3.mode_chip.set_visible(false);
                    v3.refresh();
                });
            *v2.debounce.borrow_mut() = Some(id);
        });
        let v2 = v.clone();
        clear_mode.connect_clicked(move |_| {
            *v2.mode.borrow_mut() = Mode::Normal;
            v2.mode_chip.set_visible(false);
            v2.refresh();
        });
        v
    }

    pub fn widget(&self) -> &Paned {
        &self.root
    }

    fn factory(&self) -> gtk4::SignalListItemFactory {
        let factory = gtk4::SignalListItemFactory::new();
        let v = self.clone();
        factory.connect_setup(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let hbox = GtkBox::new(Orientation::Horizontal, 6);
            let area = DrawingArea::new();
            area.set_size_request(X0 * 2 + LANE_SP, ROW_H);
            let data: Rc<RefCell<Option<HRow>>> = Rc::new(RefCell::new(None));
            let d2 = data.clone();
            area.set_draw_func(move |_a, cr, _w, h| {
                let r = d2.borrow();
                let Some(r) = r.as_ref() else { return };
                match &r.graph {
                    Some(g) => draw_graph_row(cr, g, h, r.is_head),
                    None => {
                        let (cr_, cg, cb) = LANE_COLORS[0];
                        cr.set_source_rgb(cr_, cg, cb);
                        cr.arc(X0 as f64, h as f64 / 2.0, DOT_R, 0.0, std::f64::consts::TAU);
                        let _ = cr.fill();
                    }
                }
            });
            hbox.append(&area);
            let info = GtkBox::new(Orientation::Vertical, 1);
            info.set_hexpand(true);
            info.set_valign(gtk4::Align::Center);
            let top = GtkBox::new(Orientation::Horizontal, 4);
            let badges = GtkBox::new(Orientation::Horizontal, 4);
            let summary = Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            top.append(&badges);
            top.append(&summary);
            let meta = Label::builder()
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .css_classes(["dim-label", "caption"])
                .build();
            info.append(&top);
            info.append(&meta);
            hbox.append(&info);

            // Bırakma hedefi: sürüklenen dosyaları bu commit'e kat.
            let drop = gtk4::DropTarget::new(
                glib::Type::STRING,
                gtk4::gdk::DragAction::MOVE | gtk4::gdk::DragAction::COPY,
            );
            let hb = hbox.clone();
            drop.connect_enter(move |_, _, _| {
                hb.add_css_class("drop-hover");
                gtk4::gdk::DragAction::MOVE
            });
            let hb = hbox.clone();
            drop.connect_leave(move |_| hb.remove_css_class("drop-hover"));
            let (hb, d3, v2) = (hbox.clone(), data.clone(), v.clone());
            drop.connect_drop(move |_, value, _, _| {
                hb.remove_css_class("drop-hover");
                let paths = paths_from_drop(value);
                let commit = d3.borrow().as_ref().map(|r| r.commit.clone());
                match commit {
                    Some(c) if !paths.is_empty() => {
                        v2.absorb(c, paths);
                        true
                    }
                    _ => false,
                }
            });
            hbox.add_controller(drop);
            attach(
                &hbox,
                Rc::new(RowW {
                    area,
                    badges,
                    summary,
                    meta,
                    data,
                }),
            );
            item.set_child(Some(&hbox));
        });
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let (Some(row), Some(obj)) = (item.child(), item.item()) else {
                return;
            };
            let (Some(w), Some(r)) = (attached::<RowW>(&row), boxed::<HRow>(&obj)) else {
                return;
            };
            w.area
                .set_size_request(X0 * 2 + r.lanes as i32 * LANE_SP, ROW_H);
            while let Some(c) = w.badges.first_child() {
                w.badges.remove(&c);
            }
            for l in &r.labels {
                let css = if l.starts_with('🏷') {
                    "ref-tag"
                } else if l.contains('/') {
                    "ref-remote"
                } else {
                    "ref-local"
                };
                w.badges.append(
                    &Label::builder()
                        .label(l)
                        .css_classes(["ref-badge", css])
                        .build(),
                );
            }
            w.summary.set_text(&r.commit.summary);
            if r.is_head {
                w.summary.add_css_class("branch-head");
            } else {
                w.summary.remove_css_class("branch-head");
            }
            w.meta.set_text(&format!(
                "{} · {} · {}",
                r.commit.short,
                r.commit.author,
                rel_time(r.commit.time)
            ));
            *w.data.borrow_mut() = Some(r);
            w.area.queue_draw();
        });
        factory
    }

    fn absorb(&self, c: CommitInfo, paths: Vec<String>) {
        let ctx = self.ctx.clone();
        let ctx2 = ctx.clone();
        dialogs::confirm(
            ctx.parent().as_ref(),
            "Değişiklikleri commit'e ekle",
            &format!(
                "{} dosyadaki değişiklikler “{}” ({}) commit'ine eklenecek ve sonraki commit'ler yeniden yazılacak.\n\nPush edilmiş bir commit'i değiştirirseniz zorla itme gerekir. İşlem geçmişinden geri alınabilir.",
                paths.len(),
                c.summary,
                c.short
            ),
            move || {
                let repo = ctx2.repo_or_err();
                let ctx3 = ctx2.clone();
                let oid = c.oid.clone();
                ctx2.run_bg(
                    move || {
                        repo.and_then(|r| branch_core::commit::absorb_into_commit(&r, &oid, &paths))
                            .map_err(UiError::from)
                    },
                    move |r| match r {
                        Ok(_) => ctx3.emit(AppEvent::Message {
                            text: "✓ değişiklikler commit'e eklendi".into(),
                            refresh: true,
                        }),
                        Err(e) => dialogs::show_error(&ctx3, &e, None),
                    },
                );
            },
        );
    }

    fn build_actions(&self) {
        let revert = ic::button(ic::UNDO, "Revert…");
        revert.set_tooltip_text(Some("Bu commit'i tersine çeviren yeni bir commit oluştur"));
        let cherry = ic::button(ic::CHERRY, "Cherry-pick…");
        cherry.set_tooltip_text(Some("Bu commit'i mevcut dala uygula"));
        let branch = ic::button(ic::BRANCH, "Buradan dal…");
        let tag = ic::button(ic::TAG, "Etiketle…");
        let copy = ic::icon_button(ic::COPY, "SHA'yı kopyala");
        for b in [&revert, &cherry, &branch, &tag, &copy] {
            self.detail_actions.append(b);
        }

        let v = self.clone();
        revert.connect_clicked(move |_| {
            let Some(oid) = v.selected.borrow().clone() else { return };
            let ctx = v.ctx.clone();
            let short: String = oid.chars().take(7).collect();
            dialogs::confirm(
                ctx.parent().as_ref(),
                "Commit'i geri al (revert)",
                &format!("{short} commit'inin değişikliklerini tersine çeviren yeni bir commit oluşturulacak. Geçmiş yeniden yazılmaz; push edilmiş commit'ler için güvenlidir."),
                {
                    let ctx = ctx.clone();
                    move || {
                        let repo = ctx.repo_or_err();
                        let cfg = ctx.cfg.borrow().clone();
                        ctx.spawn(move || AppEvent::op_event("revert", repo.and_then(|mut r| branch_core::merge::revert(&mut r, &cfg, &oid).map(|_| ()))));
                    }
                },
            );
        });
        let v = self.clone();
        cherry.connect_clicked(move |_| {
            let Some(oid) = v.selected.borrow().clone() else { return };
            let ctx = v.ctx.clone();
            let short: String = oid.chars().take(7).collect();
            dialogs::confirm(
                ctx.parent().as_ref(),
                "Cherry-pick",
                &format!("{short} commit'inin değişiklikleri mevcut dala yeni bir commit olarak uygulanacak. Çakışma çıkarsa çözüm aracı açılır."),
                {
                    let ctx = ctx.clone();
                    move || {
                        let repo = ctx.repo_or_err();
                        let cfg = ctx.cfg.borrow().clone();
                        ctx.spawn(move || AppEvent::op_event("cherry-pick", repo.and_then(|r| branch_core::merge::cherry_pick(&r, &cfg, &oid).map(|_| ()))));
                    }
                },
            );
        });
        let v = self.clone();
        branch.connect_clicked(move |_| {
            let Some(oid) = v.selected.borrow().clone() else {
                return;
            };
            let ctx = v.ctx.clone();
            dialogs::input(
                ctx.parent().as_ref(),
                "Bu commit'ten yeni dal",
                "dal adı",
                None,
                {
                    let ctx = ctx.clone();
                    move |name| {
                        let repo = ctx.repo_or_err();
                        ctx.spawn(move || {
                            AppEvent::op_event(
                                "dal oluştur",
                                repo.and_then(|r| {
                                    branch_core::branches::create(&r, &name, Some(&oid))
                                }),
                            )
                        });
                    }
                },
            );
        });
        let v = self.clone();
        tag.connect_clicked(move |_| {
            let Some(oid) = v.selected.borrow().clone() else {
                return;
            };
            let ctx = v.ctx.clone();
            dialogs::input(
                ctx.parent().as_ref(),
                "Etiket ekle",
                "etiket adı (örn. v1.0.0)",
                None,
                {
                    let ctx = ctx.clone();
                    move |name| {
                        let repo = ctx.repo_or_err();
                        ctx.spawn(move || {
                            AppEvent::op_event(
                                "etiket",
                                repo.and_then(|r| {
                                    branch_core::branches::tag_create(&r, &name, Some(&oid), None)
                                }),
                            )
                        });
                    }
                },
            );
        });
        let v = self.clone();
        copy.connect_clicked(move |b| {
            let sel = v.selected.borrow().clone();
            if let Some(oid) = sel {
                b.clipboard().set_text(&oid);
                v.ctx.say("SHA panoya kopyalandı");
            }
        });
    }

    fn show_detail(&self, c: &CommitInfo) {
        *self.selected.borrow_mut() = Some(c.oid.clone());
        self.detail_title.set_text(&c.summary);
        let parents: Vec<String> = c
            .parents
            .iter()
            .map(|p| p.chars().take(7).collect())
            .collect();
        self.detail_meta.set_text(&format!(
            "{} · {} <{}> · {}{}",
            c.short,
            c.author,
            c.email,
            rel_time(c.time),
            if parents.is_empty() {
                String::new()
            } else {
                format!(" · ebeveyn: {}", parents.join(", "))
            }
        ));
        let body = c
            .message
            .trim()
            .strip_prefix(c.summary.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        self.detail_body.set_visible(!body.is_empty());
        self.detail_body.set_text(&body);
        self.detail_actions.set_visible(true);
        self.files.show_placeholder("Dosyalar yükleniyor…");

        let repo = self.ctx.repo_or_err();
        let oid = c.oid.clone();
        let v = self.clone();
        self.ctx.run_bg(
            move || {
                repo.and_then(|r| branch_core::history::commit_files(&r, &oid))
                    .map(|f| (oid, f))
                    .map_err(|e| e.to_string())
            },
            move |r| match r {
                Ok((oid, files)) if v.selected.borrow().as_deref() == Some(oid.as_str()) => {
                    v.files.show_files(&files, "Bu commit dosya değiştirmiyor");
                }
                Ok(_) => {}
                Err(e) => v.files.show_placeholder(&e),
            },
        );
    }

    fn clear_detail(&self) {
        *self.selected.borrow_mut() = None;
        self.detail_title.set_text("");
        self.detail_meta.set_text("");
        self.detail_body.set_visible(false);
        self.detail_actions.set_visible(false);
        self.files.show_empty(
            ic::HISTORY,
            "Bir commit seçin",
            "Commit'in değiştirdiği dosyalar burada görünür.",
        );
    }

    pub fn clear(&self, placeholder: &str) {
        self.store.remove_all();
        self.graph.borrow_mut().clear();
        self.empty_label.set_text(placeholder);
        self.list_stack.set_visible_child_name("empty");
        self.clear_detail();
    }

    /// Dosya geçmişi kipini aç.
    pub fn show_file_history(&self, path: &str) {
        *self.mode.borrow_mut() = Mode::File(path.to_string());
        self.search.set_text("");
        self.mode_label.set_text(&format!("dosya: {path}"));
        self.mode_chip.set_visible(true);
        // set_text arama sinyalini tetikler; kipi gecikmeden sonra ezmesin.
        if let Some(id) = self.debounce.borrow_mut().take() {
            id.remove();
        }
        self.refresh();
    }

    /// Depo değişti: kipi ve sayfalamayı sıfırla.
    pub fn reset(&self) {
        *self.mode.borrow_mut() = Mode::Normal;
        self.mode_chip.set_visible(false);
        self.limit.set(PAGE);
        self.exhausted.set(false);
        if !self.search.text().is_empty() {
            self.search.set_text("");
        }
        self.clear_detail();
    }

    /// Mevcut kipe göre yeniden yükle (pencere yenilemesi de bunu çağırır).
    pub fn refresh(&self) {
        let mode = self.mode.borrow().clone();
        let limit = self.limit.get();
        let Some(path) = self.ctx.repo_path.borrow().clone() else {
            return;
        };
        let this_gen = self.generation.get() + 1;
        self.generation.set(this_gen);
        self.loading.set(true);
        let v = self.clone();
        self.ctx.run_bg(
            move || -> Result<HistoryData, String> {
                let repo = branch_core::repo::open(&path).map_err(|e| e.to_string())?;
                let commits = match &mode {
                    Mode::Normal => branch_core::history::history(&repo, limit),
                    Mode::Search(q) => branch_core::history::search(&repo, q, 20_000, 1000),
                    Mode::File(p) => branch_core::history::file_history(&repo, p, 20_000, 1000),
                }
                .map_err(|e| e.to_string())?;
                // Graf yalnız tam geçmişte anlamlı; arama/dosya kipinde nokta.
                let graph = if mode == Mode::Normal {
                    branch_core::history::compute_graph(&commits)
                } else {
                    Vec::new()
                };
                let labels = branch_core::history::ref_labels(&repo);
                let head = repo
                    .head()
                    .ok()
                    .and_then(|h| h.target())
                    .map(|o| o.to_string());
                Ok(HistoryData {
                    commits,
                    graph,
                    labels,
                    head,
                })
            },
            move |r| {
                if v.generation.get() != this_gen {
                    return; // daha yeni bir istek var
                }
                v.loading.set(false);
                match r {
                    Ok(data) => {
                        let normal = *v.mode.borrow() == Mode::Normal;
                        v.exhausted.set(!normal || data.commits.len() < limit);
                        v.apply(&data);
                    }
                    Err(e) => v.clear(&e),
                }
            },
        );
    }

    fn load_more(&self) {
        if self.loading.get() || self.exhausted.get() || *self.mode.borrow() != Mode::Normal {
            return;
        }
        self.limit.set(self.limit.get() + PAGE);
        self.refresh();
    }

    /// Yüklenen veriyi listeye uygula; önek aynıysa yalnız yeni kuyruğu ekle.
    fn apply(&self, data: &HistoryData) {
        if data.commits.is_empty() {
            let text = match &*self.mode.borrow() {
                Mode::Normal => {
                    "Henüz commit yok — Değişiklikler sayfasından ilk commit'i oluşturun"
                        .to_string()
                }
                Mode::Search(q) => format!("“{q}” için sonuç yok"),
                Mode::File(p) => format!("{p} için geçmiş bulunamadı"),
            };
            self.clear(&text);
            return;
        }
        self.list_stack.set_visible_child_name("list");
        let lanes = data
            .graph
            .iter()
            .map(|r| r.before.len().max(r.after.len()).max(r.lane + 1))
            .max()
            .unwrap_or(1)
            .clamp(1, 24);
        let empty = HashMap::new();
        let labels = if data.labels.is_empty() {
            &empty
        } else {
            &data.labels
        };
        let make = |i: usize, c: &CommitInfo| -> glib::Object {
            glib::BoxedAnyObject::new(HRow {
                commit: c.clone(),
                graph: data.graph.get(i).cloned(),
                labels: labels.get(&c.oid).cloned().unwrap_or_default(),
                is_head: data.head.as_deref() == Some(c.oid.as_str()),
                lanes,
            })
            .upcast()
        };
        let old_n = self.store.n_items() as usize;
        let old_graph = self.graph.borrow().clone();
        let same_prefix = old_n > 0
            && old_n <= data.commits.len()
            && old_graph.len() == old_n
            && data.graph.len() >= old_n
            && old_graph[..] == data.graph[..old_n]
            && self
                .store
                .item(0)
                .and_then(|o| boxed::<HRow>(&o))
                .map(|r| r.commit.oid)
                == data.commits.first().map(|c| c.oid.clone())
            && self
                .store
                .item(0)
                .and_then(|o| boxed::<HRow>(&o))
                .map(|r| r.lanes)
                == Some(lanes);
        if same_prefix && old_n < data.commits.len() {
            let tail: Vec<glib::Object> = data
                .commits
                .iter()
                .enumerate()
                .skip(old_n)
                .map(|(i, c)| make(i, c))
                .collect();
            self.store.splice(old_n as u32, 0, &tail);
        } else if !same_prefix || old_n != data.commits.len() {
            let all: Vec<glib::Object> = data
                .commits
                .iter()
                .enumerate()
                .map(|(i, c)| make(i, c))
                .collect();
            self.store.splice(0, old_n as u32, &all);
        } else {
            // Aynı commit listesi: rozet/HEAD değişmiş olabilir, satırları tazele.
            let all: Vec<glib::Object> = data
                .commits
                .iter()
                .enumerate()
                .map(|(i, c)| make(i, c))
                .collect();
            self.store.splice(0, old_n as u32, &all);
        }
        *self.graph.borrow_mut() = data.graph.clone();

        // Seçimi koru.
        let sel = self.selected.borrow().clone();
        match sel.and_then(|oid| data.commits.iter().position(|c| c.oid == oid)) {
            Some(i) => self.selection.set_selected(i as u32),
            None => {
                self.selection.set_selected(gtk4::INVALID_LIST_POSITION);
                self.clear_detail();
            }
        }
    }

    pub fn len(&self) -> usize {
        self.store.n_items() as usize
    }
}

/// Tek satır graf çizimi: geçiş hatları, kenarlar (eğriler) ve commit noktası.
fn draw_graph_row(cr: &gtk4::cairo::Context, g: &GraphRow, h: i32, is_head: bool) {
    let h = h as f64;
    let mid = h / 2.0;
    let lanes = g.before.len().max(g.after.len()).max(g.lane + 1);
    let x_of = |i: usize| (X0 + i as i32 * LANE_SP) as f64;

    cr.set_line_width(2.0);
    cr.set_line_cap(gtk4::cairo::LineCap::Round);

    for i in 0..lanes {
        let x = x_of(i);
        let b = g.before.get(i).copied().unwrap_or(false);
        let a = g.after.get(i).copied().unwrap_or(false);
        let is_edge_start = g.edges.iter().any(|(f, _)| *f == i);
        let is_edge_end = g.edges.iter().any(|(_, t)| *t == i);
        let (r, gg, bb) = LANE_COLORS[i % LANE_COLORS.len()];
        cr.set_source_rgb(r, gg, bb);

        if b && a && !is_edge_start && !is_edge_end {
            cr.move_to(x, 0.0);
            cr.line_to(x, h);
            let _ = cr.stroke();
        } else {
            if b {
                cr.move_to(x, 0.0);
                cr.line_to(x, mid);
                let _ = cr.stroke();
            }
            if a && !is_edge_end {
                cr.move_to(x, mid);
                cr.line_to(x, h);
                let _ = cr.stroke();
            }
        }
    }

    for (f, t) in &g.edges {
        let (xf, xt) = (x_of(*f), x_of(*t));
        let (r, gg, bb) = LANE_COLORS[*t.max(f) % LANE_COLORS.len()];
        cr.set_source_rgb(r, gg, bb);
        cr.move_to(xf, mid);
        if f == t {
            cr.line_to(xt, h);
        } else {
            cr.curve_to(xf, mid + h * 0.35, xt, h - h * 0.35, xt, h);
        }
        let _ = cr.stroke();
    }

    let xd = x_of(g.lane);
    let (r, gg, bb) = LANE_COLORS[g.lane % LANE_COLORS.len()];
    cr.set_source_rgb(r, gg, bb);
    let radius = if is_head { DOT_R + 1.5 } else { DOT_R };
    cr.arc(xd, mid, radius, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
    if is_head {
        // HEAD: içi boş halka (tema arka planı rengiyle).
        if crate::ui::theme::is_dark() {
            cr.set_source_rgb(0.067, 0.071, 0.078);
        } else {
            cr.set_source_rgb(1.0, 1.0, 1.0);
        }
        cr.arc(xd, mid, radius * 0.5, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
    }
}
