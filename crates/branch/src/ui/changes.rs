//! Değişiklikler görünümü: aşamalanmamış/aşamalanmış listeler, diff, commit
//! kutusu ve birleştirme/rebase/cherry-pick tamamlama çubuğu.
//!
//! Listeler sanallaştırılmış `GtkListView`'dur: yalnız ekranda görünen
//! satırlar için widget oluşturulur, böylece on binlerce değişiklikte de
//! arayüz akıcı kalır. Ağaç kipinde dosyalar klasörlere katlanır.
//! Seçim: Ctrl/Shift ile çoklu; Boşluk = aşamala/çıkar, Delete = geri at.
//! Satırlar (ve seçimler) Sanal Dallar sütunlarına ya da Geçmiş'teki bir
//! commit'e sürüklenebilir.

use crate::ui::app::{AppEvent, DiffTarget, SharedCtx, UiError, attach, attached, boxed, text_of};
use crate::ui::dialogs;
use crate::ui::diff_view::DiffView;
use crate::ui::filetree::{self, Node, NodeKind, TreeState};
use crate::ui::icons::{self as ic, icon_button};
use branch_core::diff::ChangeKind;
use branch_core::status::{FileEntry, RepoStatus};
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, CheckButton, Label, Orientation, Paned, ScrolledWindow, TextView,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Sanallaştırılmış dosya listesi
// ---------------------------------------------------------------------------

/// Dosya seçilince çağrılan geri çağırma.
type SelectFn = Rc<dyn Fn(Option<FileEntry>)>;

struct ListShared {
    ctx: SharedCtx,
    staged: bool,
    store: gtk4::gio::ListStore,
    selection: gtk4::MultiSelection,
    entries: RefCell<Vec<FileEntry>>,
    nodes: RefCell<Vec<Node>>,
    state: RefCell<TreeState>,
    tree: Cell<bool>,
    filter: RefCell<String>,
    on_select: RefCell<Option<SelectFn>>,
}

#[derive(Clone)]
pub struct FileList {
    shared: Rc<ListShared>,
    pub stack: gtk4::Stack,
}

struct RowW {
    indent: GtkBox,
    toggle: Button,
    folder: gtk4::Image,
    badge: Label,
    name: Label,
    dir: Label,
    add: Label,
    del: Label,
    discard: Button,
    primary: Button,
    resolve: Button,
    staged: bool,
    node: RefCell<Option<Node>>,
    pos: Cell<u32>,
}

impl FileList {
    fn new(ctx: &SharedCtx, staged: bool, empty_text: &str) -> Self {
        let store = gtk4::gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk4::MultiSelection::new(Some(store.clone()));
        let shared = Rc::new(ListShared {
            ctx: ctx.clone(),
            staged,
            store,
            selection: selection.clone(),
            entries: RefCell::new(Vec::new()),
            nodes: RefCell::new(Vec::new()),
            state: RefCell::new(TreeState::default()),
            tree: Cell::new(true),
            filter: RefCell::new(String::new()),
            on_select: RefCell::new(None),
        });

        let factory = gtk4::SignalListItemFactory::new();
        let sh = shared.clone();
        factory.connect_setup(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let row = GtkBox::new(Orientation::Horizontal, 6);
            let indent = GtkBox::new(Orientation::Horizontal, 0);
            let toggle = Button::from_icon_name(ic::CARET_RIGHT);
            toggle.add_css_class("flat");
            toggle.add_css_class("tree-toggle");
            toggle.set_valign(Align::Center);
            let folder = gtk4::Image::from_icon_name(ic::FOLDER);
            folder.add_css_class("folder-icon");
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
            let discard = icon_button(ic::UNDO, "Değişiklikleri geri at… (Delete)");
            discard.add_css_class("danger");
            let (picon, ptip) = if sh.staged {
                (ic::REMOVE, "Aşamadan çıkar (Boşluk)")
            } else {
                (ic::ADD, "Aşamala (Boşluk)")
            };
            let primary = icon_button(picon, ptip);
            let resolve = Button::builder()
                .label("Çöz")
                .css_classes(["flat"])
                .valign(Align::Center)
                .build();
            for w in [
                indent.upcast_ref::<gtk4::Widget>(),
                toggle.upcast_ref(),
                folder.upcast_ref(),
                badge.upcast_ref(),
                name.upcast_ref(),
                dir.upcast_ref(),
                add.upcast_ref(),
                del.upcast_ref(),
                resolve.upcast_ref(),
                discard.upcast_ref(),
                primary.upcast_ref(),
            ] {
                row.append(w);
            }
            discard.set_visible(!sh.staged);
            let w = Rc::new(RowW {
                indent,
                toggle: toggle.clone(),
                folder,
                badge,
                name,
                dir,
                add,
                del,
                discard: discard.clone(),
                primary: primary.clone(),
                resolve: resolve.clone(),
                staged: sh.staged,
                node: RefCell::new(None),
                pos: Cell::new(0),
            });

            let (s2, w2) = (sh.clone(), w.clone());
            toggle.connect_clicked(move |_| {
                let node = w2.node.borrow().clone();
                if let Some(Node {
                    kind: NodeKind::Folder { path, expanded, .. },
                    ..
                }) = node
                {
                    filetree::toggle(&mut s2.state.borrow_mut(), &path, expanded);
                    rebuild(&s2);
                }
            });
            let (s2, w2) = (sh.clone(), w.clone());
            primary.connect_clicked(move |_| {
                let node = w2.node.borrow().clone();
                if let Some(n) = node {
                    let paths = n.paths(&s2.entries.borrow());
                    stage_op(&s2.ctx, s2.staged, paths);
                }
            });
            let (s2, w2) = (sh.clone(), w.clone());
            discard.connect_clicked(move |_| {
                let node = w2.node.borrow().clone();
                if let Some(n) = node {
                    let entries = s2.entries.borrow().clone();
                    discard_op(&s2.ctx, n.paths(&entries), &entries);
                }
            });
            let ctx = sh.ctx.clone();
            resolve.connect_clicked(move |_| dialogs::conflict_resolver(&ctx));

            // Sürükle: satır seçiliyse tüm seçim, değilse yalnız bu satır.
            if !sh.staged {
                let src = gtk4::DragSource::new();
                src.set_actions(gtk4::gdk::DragAction::MOVE | gtk4::gdk::DragAction::COPY);
                let (s2, w2) = (sh.clone(), w.clone());
                src.connect_prepare(move |_, _, _| {
                    let node = w2.node.borrow().clone()?;
                    let paths = if s2.selection.is_selected(w2.pos.get()) {
                        selected_paths(&s2)
                    } else {
                        node.paths(&s2.entries.borrow())
                    };
                    if paths.is_empty() {
                        return None;
                    }
                    Some(gtk4::gdk::ContentProvider::for_value(
                        &paths.join("\n").to_value(),
                    ))
                });
                row.add_controller(src);
            }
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
            let (Some(w), Some(node)) = (attached::<RowW>(&row), boxed::<Node>(&obj)) else {
                return;
            };
            w.pos.set(item.position());
            w.indent.set_width_request(node.depth as i32 * 14);
            match &node.kind {
                NodeKind::Folder {
                    name,
                    count,
                    expanded,
                    ..
                } => {
                    w.toggle.set_visible(true);
                    w.toggle.set_icon_name(if *expanded {
                        ic::CARET
                    } else {
                        ic::CARET_RIGHT
                    });
                    w.folder.set_visible(true);
                    w.badge.set_visible(false);
                    w.name.set_text(name);
                    w.name.set_tooltip_text(Some(name));
                    w.name.remove_css_class("file-path");
                    w.name.add_css_class("heading");
                    w.dir.set_text(&format!("{count} dosya"));
                    w.add.set_visible(false);
                    w.del.set_visible(false);
                    w.resolve.set_visible(false);
                    w.primary.set_visible(true);
                    w.discard.set_visible(!w.staged);
                }
                NodeKind::File(e) => {
                    w.toggle.set_visible(false);
                    w.folder.set_visible(false);
                    w.badge.set_visible(true);
                    set_badge(&w.badge, e.kind);
                    let (file, parent) = match e.path.rsplit_once('/') {
                        Some((d, f)) => (f.to_string(), d.to_string()),
                        None => (e.path.clone(), String::new()),
                    };
                    w.name.set_text(&file);
                    w.name.set_tooltip_text(Some(&e.path));
                    w.name.remove_css_class("heading");
                    w.name.add_css_class("file-path");
                    // Ağaç kipinde klasör zaten görünür; düz listede soluk klasör yolu.
                    w.dir.set_text(if node.depth == 0 { &parent } else { "" });
                    let (p, m) = if w.staged {
                        (e.staged_plus, e.staged_minus)
                    } else {
                        (e.workdir_plus, e.workdir_minus)
                    };
                    w.add.set_visible(p + m > 0);
                    w.del.set_visible(p + m > 0);
                    w.add.set_text(&format!("+{p}"));
                    w.del.set_text(&format!("−{m}"));
                    let conflicted = e.kind == ChangeKind::Conflicted;
                    w.resolve.set_visible(conflicted);
                    w.primary.set_visible(!conflicted);
                    w.discard.set_visible(!w.staged && !conflicted);
                }
            }
            *w.node.borrow_mut() = Some(node);
        });
        let view = gtk4::ListView::new(Some(selection.clone()), Some(factory));
        view.add_css_class("rich-list");
        let scroll = ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let stack = gtk4::Stack::new();
        stack.add_named(&scroll, Some("list"));
        let empty_box = GtkBox::new(Orientation::Vertical, 0);
        empty_box.add_css_class("card");
        empty_box.append(
            &Label::builder()
                .label(empty_text)
                .wrap(true)
                .justify(gtk4::Justification::Center)
                .vexpand(true)
                .css_classes(["dim-label"])
                .build(),
        );
        stack.add_named(&empty_box, Some("empty"));
        stack.set_vexpand(true);
        stack.set_visible_child_name("empty");

        // Tek dosya seçilince diff.
        let sh = shared.clone();
        selection.connect_selection_changed(move |sel, _, _| {
            let bits = sel.selection();
            if bits.size() != 1 {
                return;
            }
            let pos = bits.nth(0);
            let node = sh.nodes.borrow().get(pos as usize).cloned();
            let cb = sh.on_select.borrow().clone();
            if let (
                Some(Node {
                    kind: NodeKind::File(e),
                    ..
                }),
                Some(cb),
            ) = (node, cb)
            {
                cb(Some(e));
            }
        });
        // Enter / çift tık: klasörü aç-kapa.
        let sh = shared.clone();
        view.connect_activate(move |_, pos| {
            let node = sh.nodes.borrow().get(pos as usize).cloned();
            if let Some(Node {
                kind: NodeKind::Folder { path, expanded, .. },
                ..
            }) = node
            {
                filetree::toggle(&mut sh.state.borrow_mut(), &path, expanded);
                rebuild(&sh);
            }
        });
        // Klavye: Boşluk = aşamala/çıkar, Delete = geri at.
        let keys = gtk4::EventControllerKey::new();
        let sh = shared.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            use gtk4::gdk::Key;
            match key {
                Key::space => {
                    let p = selected_paths(&sh);
                    if !p.is_empty() {
                        stage_op(&sh.ctx, sh.staged, p);
                    }
                    glib::Propagation::Stop
                }
                Key::Delete | Key::KP_Delete if !sh.staged => {
                    let p = selected_paths(&sh);
                    if !p.is_empty() {
                        let entries = sh.entries.borrow().clone();
                        discard_op(&sh.ctx, p, &entries);
                    }
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        view.add_controller(keys);
        FileList { shared, stack }
    }

    pub fn set_entries(&self, entries: Vec<FileEntry>) {
        let empty = entries.is_empty();
        *self.shared.entries.borrow_mut() = entries;
        rebuild(&self.shared);
        self.stack
            .set_visible_child_name(if empty { "empty" } else { "list" });
    }

    pub fn set_tree(&self, tree: bool) {
        self.shared.tree.set(tree);
        rebuild(&self.shared);
    }

    pub fn set_filter(&self, f: &str) {
        *self.shared.filter.borrow_mut() = f.to_lowercase();
        rebuild(&self.shared);
    }

    pub fn reset_tree_state(&self) {
        *self.shared.state.borrow_mut() = TreeState::default();
    }

    pub fn len(&self) -> usize {
        self.shared.entries.borrow().len()
    }

    /// Seçili yollar; seçim yoksa tüm (filtrelenmiş) dosyalar.
    pub fn selected_or_all(&self) -> Vec<String> {
        let sel = selected_paths(&self.shared);
        if !sel.is_empty() {
            return sel;
        }
        let f = self.shared.filter.borrow().clone();
        self.shared
            .entries
            .borrow()
            .iter()
            .filter(|e| f.is_empty() || e.path.to_lowercase().contains(&f))
            .map(|e| e.path.clone())
            .collect()
    }

    pub fn unselect_all(&self) {
        self.shared.selection.unselect_all();
    }

    pub fn entries(&self) -> Vec<FileEntry> {
        self.shared.entries.borrow().clone()
    }

    fn on_select(&self, f: impl Fn(Option<FileEntry>) + 'static) {
        *self.shared.on_select.borrow_mut() = Some(Rc::new(f));
    }
}

fn rebuild(sh: &ListShared) {
    let nodes = filetree::visible(
        &sh.entries.borrow(),
        sh.tree.get(),
        &sh.filter.borrow(),
        &sh.state.borrow(),
    );
    let objs: Vec<glib::Object> = nodes
        .iter()
        .map(|n| glib::BoxedAnyObject::new(n.clone()).upcast())
        .collect();
    *sh.nodes.borrow_mut() = nodes;
    let n = sh.store.n_items();
    sh.store.splice(0, n, &objs);
}

fn selected_paths(sh: &ListShared) -> Vec<String> {
    let bits = sh.selection.selection();
    let nodes = sh.nodes.borrow();
    let entries = sh.entries.borrow();
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for i in 0..bits.size() {
        if let Some(n) = nodes.get(bits.nth(i as u32) as usize) {
            for p in n.paths(&entries) {
                if seen.insert(p.clone()) {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn stage_op(ctx: &SharedCtx, staged: bool, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    let repo = ctx.repo_or_err();
    ctx.spawn(move || {
        let r = repo.and_then(|r| {
            if staged {
                branch_core::stage::unstage_paths(&r, &paths)
            } else {
                branch_core::stage::stage_paths(&r, &paths)
            }
        });
        AppEvent::op_event(
            if staged {
                "aşamadan çıkarma"
            } else {
                "aşamalama"
            },
            r,
        )
    });
}

fn discard_op(ctx: &SharedCtx, paths: Vec<String>, entries: &[FileEntry]) {
    if paths.is_empty() {
        return;
    }
    let set: std::collections::HashSet<&String> = paths.iter().collect();
    let untracked = entries
        .iter()
        .filter(|e| e.kind == ChangeKind::New && !e.staged && set.contains(&e.path))
        .count();
    let text = if paths.len() == 1 {
        if untracked == 1 {
            format!(
                "Takipsiz '{}' dosyası diskten silinecek. Bu işlem geri alınamaz.",
                paths[0]
            )
        } else {
            format!(
                "'{}' dosyasındaki aşamalanmamış değişiklikler geri atılacak. İşlem geçmişinden geri getirilebilir.",
                paths[0]
            )
        }
    } else {
        format!(
            "{} dosyadaki aşamalanmamış değişiklikler geri atılacak.{}",
            paths.len(),
            if untracked > 0 {
                format!(" Bunların {untracked} tanesi takipsiz ve kalıcı olarak silinecek.")
            } else {
                " İşlem geçmişinden geri getirilebilir.".into()
            }
        )
    };
    let ctx2 = ctx.clone();
    dialogs::confirm_destructive(
        ctx.parent().as_ref(),
        "Değişiklikleri geri at",
        &text,
        "Geri at",
        move || {
            let repo = ctx2.repo_or_err();
            ctx2.spawn(move || {
                AppEvent::op_event(
                    "geri atma",
                    repo.and_then(|r| branch_core::stage::discard_workdir_paths(&r, &paths)),
                )
            });
        },
    );
}

// ---------------------------------------------------------------------------
// Değişiklikler sayfası
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct ChangesView {
    ctx: SharedCtx,
    root: Paned,
    pub diff: DiffView,
    unstaged: FileList,
    staged: FileList,
    unstaged_count: Label,
    staged_count: Label,
    tree_btn: Button,
    file_bar: GtkBox,
    file_label: Label,
    commit_box: GtkBox,
    msg_view: TextView,
    summary_hint: Label,
    amend_check: CheckButton,
    commit_btn: Button,
    merge_box: GtkBox,
    merge_title: Label,
    merge_msg: TextView,
    finish_btn: Button,
    abort_btn: Button,
    selected: Rc<RefCell<Option<DiffTarget>>>,
    last_repo: Rc<RefCell<Option<String>>>,
}

impl ChangesView {
    pub fn new(ctx: &SharedCtx) -> Self {
        let root = Paned::new(Orientation::Horizontal);
        root.set_shrink_start_child(false);
        root.set_shrink_end_child(false);
        root.set_position(380);
        root.set_hexpand(true);
        root.set_vexpand(true);

        // --- Sol: arama + listeler ---
        let left = GtkBox::new(Orientation::Vertical, 6);
        left.set_margin_end(10);
        let search = gtk4::SearchEntry::builder()
            .placeholder_text("Dosyalarda ara…")
            .hexpand(true)
            .build();
        let tree_btn = icon_button(ic::TREE, "Klasör ağacı / düz liste");
        let top = GtkBox::new(Orientation::Horizontal, 4);
        top.append(&search);
        top.append(&tree_btn);
        left.append(&top);

        let unstaged = FileList::new(ctx, false, "Aşamalanmamış değişiklik yok");
        let staged = FileList::new(
            ctx,
            true,
            "Aşamalanmış değişiklik yok.\nDosyaları + ile ya da Boşluk tuşuyla buraya alın.",
        );

        let unstaged_count = Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["section-title"])
            .build();
        let staged_count = Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["section-title"])
            .build();
        let stage_btn = icon_button(ic::ADD, "Seçilenleri (seçim yoksa tümünü) aşamala");
        let unstage_btn = icon_button(
            ic::REMOVE,
            "Seçilenleri (seçim yoksa tümünü) aşamadan çıkar",
        );
        let discard_btn = icon_button(ic::UNDO, "Seçilenleri (seçim yoksa tümünü) geri at…");
        discard_btn.add_css_class("danger");

        let section = |title: &Label, buttons: &[&Button]| {
            let row = GtkBox::new(Orientation::Horizontal, 2);
            row.append(title);
            for b in buttons {
                row.append(*b);
            }
            row
        };
        let lists = Paned::new(Orientation::Vertical);
        lists.set_position(340);
        lists.set_vexpand(true);
        let ubox = GtkBox::new(Orientation::Vertical, 4);
        ubox.append(&section(&unstaged_count, &[&discard_btn, &stage_btn]));
        ubox.append(&unstaged.stack);
        let sbox = GtkBox::new(Orientation::Vertical, 4);
        sbox.set_margin_top(6);
        sbox.append(&section(&staged_count, &[&unstage_btn]));
        sbox.append(&staged.stack);
        lists.set_start_child(Some(&ubox));
        lists.set_end_child(Some(&sbox));
        left.append(&lists);
        let stash_btn = ic::button(ic::STASH, "Stash'e al…");
        stash_btn.add_css_class("flat");
        let stash_list_btn = ic::button(ic::STASH, "Stash listesi");
        stash_list_btn.add_css_class("flat");
        let stash_row = GtkBox::new(Orientation::Horizontal, 4);
        stash_row.append(&stash_btn);
        stash_row.append(&stash_list_btn);
        left.append(&stash_row);
        root.set_start_child(Some(&left));

        // --- Sağ: dosya başlığı + diff + commit ---
        let right = GtkBox::new(Orientation::Vertical, 8);
        right.set_margin_start(10);
        let file_label = Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::Middle)
            .css_classes(["diff-file-title"])
            .build();
        let history_btn = ic::button(ic::FILE_HISTORY, "Dosya geçmişi");
        history_btn.add_css_class("flat");
        let file_bar = GtkBox::new(Orientation::Horizontal, 6);
        file_bar.append(&file_label);
        file_bar.append(&history_btn);
        file_bar.set_visible(false);
        right.append(&file_bar);
        let diff = DiffView::new(ctx);
        diff.show_placeholder("Diff'ini görmek için bir dosya seçin");
        right.append(diff.widget());

        let commit_box = GtkBox::new(Orientation::Vertical, 4);
        let msg_view = TextView::builder()
            .wrap_mode(gtk4::WrapMode::WordChar)
            .top_margin(6)
            .bottom_margin(6)
            .left_margin(8)
            .right_margin(8)
            .build();
        let msg_scroll = ScrolledWindow::builder()
            .child(&msg_view)
            .min_content_height(84)
            .build();
        msg_scroll.add_css_class("frame");
        let summary_hint = Label::builder()
            .css_classes(["dim-label", "caption"])
            .build();
        let head = GtkBox::new(Orientation::Horizontal, 6);
        head.append(
            &Label::builder()
                .label("COMMIT MESAJI")
                .xalign(0.0)
                .hexpand(true)
                .css_classes(["section-title"])
                .build(),
        );
        head.append(&summary_hint);
        let amend_check = CheckButton::builder()
            .label("Son commit'i düzenle")
            .tooltip_text("amend: son commit'in mesajını ve içeriğini değiştir")
            .hexpand(true)
            .build();
        let commit_btn = Button::builder()
            .child(&ic::label_box(ic::COMMIT, "Commit"))
            .css_classes(["suggested-action"])
            .tooltip_text("Commit (Ctrl+Enter)")
            .build();
        let commit_row = GtkBox::new(Orientation::Horizontal, 8);
        commit_row.append(&amend_check);
        commit_row.append(&commit_btn);
        commit_box.append(&head);
        commit_box.append(&msg_scroll);
        commit_box.append(&commit_row);

        // Birleştirme / rebase / cherry-pick çubuğu.
        let merge_box = GtkBox::new(Orientation::Vertical, 4);
        let merge_title = Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["section-title", "warning"])
            .build();
        let merge_msg = TextView::builder()
            .wrap_mode(gtk4::WrapMode::WordChar)
            .top_margin(6)
            .left_margin(8)
            .build();
        let merge_scroll = ScrolledWindow::builder()
            .child(&merge_msg)
            .min_content_height(64)
            .build();
        merge_scroll.add_css_class("frame");
        let conflict_btn = ic::button(ic::MERGE, "Çakışmaları çöz…");
        let finish_btn = Button::builder().css_classes(["suggested-action"]).build();
        let abort_btn = Button::builder()
            .css_classes(["destructive-action"])
            .build();
        let merge_row = GtkBox::new(Orientation::Horizontal, 6);
        merge_row.set_halign(Align::End);
        merge_row.append(&conflict_btn);
        merge_row.append(&abort_btn);
        merge_row.append(&finish_btn);
        merge_box.append(&merge_title);
        merge_box.append(&merge_scroll);
        merge_box.append(&merge_row);
        merge_box.set_visible(false);

        right.append(&commit_box);
        right.append(&merge_box);
        root.set_end_child(Some(&right));

        let view = ChangesView {
            ctx: ctx.clone(),
            root,
            diff,
            unstaged,
            staged,
            unstaged_count,
            staged_count,
            tree_btn,
            file_bar,
            file_label,
            commit_box,
            msg_view,
            summary_hint,
            amend_check,
            commit_btn,
            merge_box,
            merge_title,
            merge_msg,
            finish_btn,
            abort_btn,
            selected: Rc::new(RefCell::new(None)),
            last_repo: Rc::new(RefCell::new(None)),
        };
        view.apply_tree_pref();
        view.wire_lists(&search, stage_btn, unstage_btn, discard_btn, history_btn);
        view.wire_commit();
        view.wire_merge(conflict_btn);
        view.wire_stash(stash_btn, stash_list_btn);
        view
    }

    pub fn widget(&self) -> &Paned {
        &self.root
    }

    fn apply_tree_pref(&self) {
        let tree = self.ctx.prefs().changes_tree;
        self.unstaged.set_tree(tree);
        self.staged.set_tree(tree);
        self.tree_btn
            .set_icon_name(if tree { ic::TREE } else { ic::FLAT });
    }

    fn wire_lists(
        &self,
        search: &gtk4::SearchEntry,
        stage_btn: Button,
        unstage_btn: Button,
        discard_btn: Button,
        history_btn: Button,
    ) {
        let (u, s) = (self.unstaged.clone(), self.staged.clone());
        search.connect_search_changed(move |e| {
            let t = e.text();
            u.set_filter(&t);
            s.set_filter(&t);
        });
        let v = self.clone();
        self.tree_btn.connect_clicked(move |_| {
            v.ctx.update_cfg(|c| c.ui.changes_tree = !c.ui.changes_tree);
            v.apply_tree_pref();
        });
        let (ctx, u) = (self.ctx.clone(), self.unstaged.clone());
        stage_btn.connect_clicked(move |_| stage_op(&ctx, false, u.selected_or_all()));
        let (ctx, s) = (self.ctx.clone(), self.staged.clone());
        unstage_btn.connect_clicked(move |_| stage_op(&ctx, true, s.selected_or_all()));
        let (ctx, u) = (self.ctx.clone(), self.unstaged.clone());
        discard_btn.connect_clicked(move |_| discard_op(&ctx, u.selected_or_all(), &u.entries()));

        // Bir listede seçim yapılınca diğerinin seçimi kalkar; diff istenir.
        let v = self.clone();
        self.unstaged.on_select(move |e| {
            if let Some(e) = e {
                v.staged.unselect_all();
                if e.kind == ChangeKind::Conflicted {
                    dialogs::conflict_resolver(&v.ctx);
                } else {
                    v.request_diff(&DiffTarget::Workdir(e.path));
                }
            }
        });
        let v = self.clone();
        self.staged.on_select(move |e| {
            if let Some(e) = e {
                v.unstaged.unselect_all();
                v.request_diff(&DiffTarget::Staged(e.path));
            }
        });
        let v = self.clone();
        history_btn.connect_clicked(move |_| {
            let sel = v.selected.borrow().clone();
            if let Some(t) = sel {
                v.ctx.emit(AppEvent::FileHistory(t.path().to_string()));
            }
        });
    }

    fn wire_commit(&self) {
        // Özet satırı uzunluğu göstergesi.
        let (ctx, hint) = (self.ctx.clone(), self.summary_hint.clone());
        self.msg_view.buffer().connect_changed(move |b| {
            let (s, e) = b.bounds();
            let text = b.text(&s, &e, false);
            let first = text.lines().next().unwrap_or("").chars().count();
            let limit = ctx.cfg.borrow().git.summary_limit;
            if limit == 0 || first == 0 {
                hint.set_text("");
                hint.remove_css_class("warning");
                return;
            }
            hint.set_text(&format!("{first}/{limit}"));
            if first > limit {
                hint.add_css_class("warning");
            } else {
                hint.remove_css_class("warning");
            }
        });

        let ctx = self.ctx.clone();
        let msg = self.msg_view.clone();
        self.amend_check.connect_toggled(move |c| {
            if c.is_active()
                && text_of(&msg).trim().is_empty()
                && let Some(Ok(repo)) = ctx.repo()
                && let Ok(head) = repo.head().and_then(|h| h.peel_to_commit())
            {
                msg.buffer()
                    .set_text(head.message().unwrap_or("").trim_end());
            }
        });

        let v = self.clone();
        self.commit_btn.connect_clicked(move |_| v.do_commit());
        // Ctrl+Enter ile commit.
        let keys = gtk4::EventControllerKey::new();
        let v = self.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            if mods.contains(gtk4::gdk::ModifierType::CONTROL_MASK)
                && matches!(key, gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter)
            {
                v.do_commit();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.msg_view.add_controller(keys);
        self.reset_message();
    }

    fn reset_message(&self) {
        let tpl = self.ctx.cfg.borrow().git.commit_template.clone();
        self.msg_view.buffer().set_text(&tpl);
    }

    fn do_commit(&self) {
        let text = text_of(&self.msg_view).trim().to_string();
        let tpl = self.ctx.cfg.borrow().git.commit_template.trim().to_string();
        let amend_on = self.amend_check.is_active();
        if !amend_on && (text.is_empty() || (!tpl.is_empty() && text == tpl)) {
            self.ctx.say("commit mesajı boş olamaz");
            self.msg_view.grab_focus();
            return;
        }
        if !amend_on && self.staged.len() == 0 {
            self.ctx
                .say("aşamalanmış değişiklik yok — önce dosyaları aşamalayın");
            return;
        }
        let cfg = self.ctx.cfg.borrow().clone();
        let repo = self.ctx.repo_or_err();
        self.commit_btn.set_sensitive(false);
        let v = self.clone();
        self.ctx.run_bg(
            move || {
                repo.and_then(|repo| {
                    if amend_on {
                        branch_core::commit::amend(
                            &repo,
                            &cfg,
                            if text.is_empty() { None } else { Some(&text) },
                        )
                    } else {
                        branch_core::commit::commit(&repo, &cfg, &text)
                    }
                })
                .map_err(UiError::from)
            },
            move |r| {
                v.commit_btn.set_sensitive(true);
                match r {
                    Ok(oid) => {
                        v.reset_message();
                        v.amend_check.set_active(false);
                        let short: String = oid.to_string().chars().take(7).collect();
                        v.ctx.emit(AppEvent::Message {
                            text: format!("✓ commit {short}"),
                            refresh: true,
                        });
                    }
                    Err(e) => dialogs::show_error(&v.ctx, &e, None),
                }
            },
        );
    }

    fn wire_merge(&self, conflict_btn: Button) {
        let ctx = self.ctx.clone();
        conflict_btn.connect_clicked(move |_| dialogs::conflict_resolver(&ctx));

        let v = self.clone();
        self.finish_btn.connect_clicked(move |_| {
            let text = text_of(&v.merge_msg).trim().to_string();
            let cfg = v.ctx.cfg.borrow().clone();
            let repo = v.ctx.repo_or_err();
            v.ctx.spawn(move || {
                let r = repo.and_then(|repo| {
                    branch_core::merge::commit_merge(
                        &repo,
                        &cfg,
                        if text.is_empty() { None } else { Some(&text) },
                    )
                    .map(|_| ())
                });
                AppEvent::op_event("tamamlama", r)
            });
        });

        let v = self.clone();
        self.abort_btn.connect_clicked(move |_| {
            let ctx2 = v.ctx.clone();
            dialogs::confirm_destructive(
                v.ctx.parent().as_ref(),
                "İşlemi iptal et",
                "Sürmekte olan işlem iptal edilecek ve depo işlem öncesine döndürülecek. Bu sırada yaptığınız çözümler kaybolur.",
                "İptal et",
                move || {
                    let repo = ctx2.repo_or_err();
                    ctx2.spawn(move || AppEvent::op_event("iptal", repo.and_then(|r| branch_core::merge::abort(&r))));
                },
            );
        });
    }

    fn wire_stash(&self, stash: Button, stash_list: Button) {
        let ctx = self.ctx.clone();
        stash.connect_clicked(move |_| {
            let ctx2 = ctx.clone();
            dialogs::input_opt(
                ctx.parent().as_ref(),
                "Stash'e al",
                "isteğe bağlı açıklama",
                None,
                true,
                move |msg| {
                    let repo = ctx2.repo_or_err();
                    let cfg = ctx2.cfg.borrow().clone();
                    ctx2.spawn(move || {
                        let r = repo.and_then(|mut repo| {
                            let m = if msg.is_empty() {
                                None
                            } else {
                                Some(msg.as_str())
                            };
                            branch_core::stash::save(&mut repo, &cfg, m, true).map(|_| ())
                        });
                        AppEvent::op_event("stash", r)
                    });
                },
            );
        });
        let ctx = self.ctx.clone();
        stash_list.connect_clicked(move |_| dialogs::stash_dialog(&ctx));
    }

    /// Status verisi geldi: listeleri ve mod çubuklarını güncelle.
    pub fn show_status(&self, st: &RepoStatus) {
        // Depo değiştiyse ağaç durumunu ve seçimi sıfırla.
        let repo = self.ctx.repo_path.borrow().clone();
        if *self.last_repo.borrow() != repo {
            *self.last_repo.borrow_mut() = repo;
            self.unstaged.reset_tree_state();
            self.staged.reset_tree_state();
            *self.selected.borrow_mut() = None;
        }
        let busy = st.in_merge;
        self.commit_box.set_visible(!busy);
        self.merge_box.set_visible(busy);
        if busy {
            let (title, finish, abort) = match st.state.as_str() {
                "rebase" => (
                    "Rebase sürüyor — çakışmaları çözüp devam edin",
                    "Rebase'e devam et",
                    "Rebase'i iptal et…",
                ),
                "cherry_pick" => (
                    "Cherry-pick sürüyor — çakışmaları çözüp tamamlayın",
                    "Cherry-pick'i tamamla",
                    "İptal et…",
                ),
                "revert" => (
                    "Revert sürüyor — çakışmaları çözüp tamamlayın",
                    "Revert'i tamamla",
                    "İptal et…",
                ),
                _ => (
                    "Birleştirme sürüyor — çakışmaları çözüp tamamlayın",
                    "Birleştirmeyi tamamla",
                    "İptal et…",
                ),
            };
            self.merge_title.set_text(title);
            self.finish_btn
                .set_child(Some(&ic::label_box(ic::CHECK, finish)));
            self.abort_btn
                .set_child(Some(&ic::label_box(ic::CLOSE, abort)));
            if let Some(m) = &st.merge_msg {
                self.merge_msg
                    .buffer()
                    .set_text(&branch_core::merge::strip_comments(m));
            }
        }

        let unstaged: Vec<FileEntry> = st
            .entries
            .iter()
            .filter(|e| e.workdir || e.kind == ChangeKind::Conflicted)
            .cloned()
            .collect();
        let staged: Vec<FileEntry> = st
            .entries
            .iter()
            .filter(|e| e.staged && e.kind != ChangeKind::Conflicted)
            .cloned()
            .collect();
        self.unstaged_count
            .set_text(&format!("AŞAMALANMAMIŞ · {}", unstaged.len()));
        self.staged_count
            .set_text(&format!("AŞAMALANMIŞ · {}", staged.len()));

        let sel = self.selected.borrow().clone();
        let still = sel.as_ref().is_some_and(|t| {
            let list = if matches!(t, DiffTarget::Staged(_)) {
                &staged
            } else {
                &unstaged
            };
            list.iter().any(|e| e.path == t.path())
        });
        self.unstaged.set_entries(unstaged);
        self.staged.set_entries(staged);

        match sel {
            Some(t) if still => self.request_diff(&t),
            _ => {
                *self.selected.borrow_mut() = None;
                self.file_bar.set_visible(false);
                if st.entries.is_empty() {
                    self.diff.show_empty(
                        ic::CHECK,
                        "Çalışma dizini temiz",
                        "Commit edilecek değişiklik yok.",
                    );
                } else {
                    self.diff
                        .show_placeholder("Diff'ini görmek için bir dosya seçin");
                }
            }
        }
    }

    pub fn clear(&self) {
        *self.selected.borrow_mut() = None;
        self.unstaged.set_entries(Vec::new());
        self.staged.set_entries(Vec::new());
        self.unstaged_count.set_text("AŞAMALANMAMIŞ · 0");
        self.staged_count.set_text("AŞAMALANMIŞ · 0");
        self.file_bar.set_visible(false);
        self.diff.show_empty(
            ic::REPO,
            "Depo seçilmedi",
            "Kenar çubuğundaki depo seçiciden bir depo ekleyin, oluşturun ya da klonlayın.",
        );
    }

    /// Seçilen dosyanın diff'ini arka plandan ister.
    pub fn request_diff(&self, target: &DiffTarget) {
        *self.selected.borrow_mut() = Some(target.clone());
        self.file_label.set_text(target.path());
        self.file_bar.set_visible(true);
        let target = target.clone();
        let repo = self.ctx.repo_or_err();
        let prefs = branch_core::diff::DiffPrefs {
            ignore_whitespace: self.ctx.prefs().diff_ignore_whitespace,
        };
        self.ctx.spawn(move || {
            let r = repo.map_err(|e| e.to_string()).and_then(|repo| {
                branch_core::diff::diff_file_with(&repo, target.side(), target.path(), prefs)
                    .map_err(|e| e.to_string())
            });
            match r {
                Ok(Some(f)) => AppEvent::DiffLoaded {
                    target,
                    result: Ok(f),
                },
                Ok(None) => AppEvent::DiffLoaded {
                    target,
                    result: Err("bu tarafta değişiklik kalmadı".into()),
                },
                Err(e) => AppEvent::DiffLoaded {
                    target,
                    result: Err(e),
                },
            }
        });
    }

    /// Diff yüklendi: hâlâ seçiliyse çiz (eski yanıtları yok say).
    pub fn show_diff(&self, target: &DiffTarget, file: &branch_core::diff::FileDiff) {
        if self.selected.borrow().as_ref() == Some(target) {
            self.diff.show(target, file);
        }
    }

    /// Tercihler değişti: liste kipini ve diff'i yeniden uygula.
    pub fn prefs_changed(&self) {
        self.apply_tree_pref();
        let sel = self.selected.borrow().clone();
        if let Some(t) = sel {
            self.request_diff(&t);
        }
    }
}

/// Sürükle-bırak yükü: satır başına bir yol.
pub fn drag_source_for_paths(widget: &impl IsA<gtk4::Widget>, paths: Vec<String>) {
    let src = gtk4::DragSource::new();
    src.set_actions(gtk4::gdk::DragAction::MOVE | gtk4::gdk::DragAction::COPY);
    let payload = paths.join("\n");
    src.connect_prepare(move |_, _, _| {
        Some(gtk4::gdk::ContentProvider::for_value(&payload.to_value()))
    });
    widget.add_controller(src);
}

/// Bırakılan yükten yolları çıkarır.
pub fn paths_from_drop(value: &glib::Value) -> Vec<String> {
    value
        .get::<String>()
        .map(|s| {
            s.lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn badge_info(kind: ChangeKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        ChangeKind::New => ("A", "kind-new", "yeni"),
        ChangeKind::Deleted => ("D", "kind-deleted", "silindi"),
        ChangeKind::Renamed => ("R", "kind-renamed", "yeniden adlandırıldı"),
        ChangeKind::Conflicted => ("!", "kind-conflicted", "çakışma"),
        ChangeKind::TypeChange => ("T", "kind-modified", "tür değişti"),
        ChangeKind::Modified => ("M", "kind-modified", "değişti"),
    }
}

fn set_badge(l: &Label, kind: ChangeKind) {
    let (icon, css, tip) = badge_info(kind);
    l.set_text(icon);
    l.set_tooltip_text(Some(tip));
    for c in [
        "kind-new",
        "kind-deleted",
        "kind-renamed",
        "kind-conflicted",
        "kind-modified",
    ] {
        l.remove_css_class(c);
    }
    l.add_css_class(css);
}

pub fn set_badge_pub(l: &Label, kind: ChangeKind) {
    set_badge(l, kind);
}

pub fn kind_badge(kind: ChangeKind) -> Label {
    let l = Label::builder()
        .valign(Align::Center)
        .css_classes(["kind-badge"])
        .build();
    set_badge(&l, kind);
    l
}
