//! Diff görüntüleme: dosya başına hunk kartları, renkli satırlar, satır
//! seçimi ve hunk/satır bazlı stage/unstage/discard düğmeleri.
//!
//! Tercihler: satır numaraları, sözcük kaydırma, sekme genişliği, birleşik ya
//! da yan yana (split) görünüm. Büyük diff'ler önce özet olarak gösterilir
//! ("Yine de göster"), böylece binlerce satırlık dosyalar arayüzü kilitlemez.
//! Boşluk farkları gizlenmişse hunk/satır işlemleri kapatılır (boşluğu yok
//! sayılmış diff'ten üretilen yama indekse güvenle uygulanamaz).

use crate::ui::app::{AppEvent, DiffTarget, SharedCtx};
use crate::ui::dialogs;
use branch_core::diff::{ChangeKind, FileDiff, Hunk};
use gtk4::gdk::RGBA;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Label, Orientation, ScrolledWindow, TextBuffer, TextTag,
    TextTagTable, TextView, WrapMode,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Son çizilen içerik: (hedef, dosyalar, boş metni).
type Rendered = (Option<DiffTarget>, Vec<FileDiff>, String);

#[derive(Clone)]
pub struct DiffView {
    ctx: SharedCtx,
    scroll: ScrolledWindow,
    host: GtkBox,
    /// "Yine de göster" için son içerik.
    last: Rc<RefCell<Option<Rendered>>>,
    force: Rc<Cell<bool>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Op {
    Stage,
    Unstage,
    Discard,
}

#[derive(Clone, Copy)]
struct Look {
    numbers: bool,
    wrap: bool,
    tab: u32,
    split: bool,
    ops: bool,
}

impl DiffView {
    pub fn new(ctx: &SharedCtx) -> Self {
        let host = GtkBox::new(Orientation::Vertical, 8);
        crate::ui::app::set_margins(&host, 4);
        let scroll = ScrolledWindow::builder()
            .child(&host)
            .hexpand(true)
            .vexpand(true)
            .build();
        DiffView {
            ctx: ctx.clone(),
            scroll,
            host,
            last: Rc::new(RefCell::new(None)),
            force: Rc::new(Cell::new(false)),
        }
    }

    pub fn widget(&self) -> &ScrolledWindow {
        &self.scroll
    }

    pub fn clear(&self) {
        while let Some(child) = self.host.first_child() {
            self.host.remove(&child);
        }
    }

    /// Boş durum mesajı.
    pub fn show_placeholder(&self, text: &str) {
        self.clear();
        self.host.append(
            &Label::builder()
                .label(text)
                .halign(Align::Center)
                .margin_top(40)
                .wrap(true)
                .css_classes(["dim-label"])
                .build(),
        );
    }

    /// İkonlu boş durum.
    pub fn show_empty(&self, icon: &str, title: &str, text: &str) {
        self.clear();
        self.host
            .append(&crate::ui::app::empty_state(icon, title, text));
    }

    fn look(&self, target: Option<&DiffTarget>) -> Look {
        let p = self.ctx.prefs();
        Look {
            numbers: p.diff_line_numbers,
            wrap: p.diff_wrap,
            tab: p.diff_tab_width.clamp(1, 16),
            split: p.diff_split,
            ops: target.is_some() && !p.diff_ignore_whitespace,
        }
    }

    /// Çalışma dizini/indeks diff'i (eylem düğmeleriyle).
    pub fn show(&self, target: &DiffTarget, file: &FileDiff) {
        self.force.set(false);
        self.render(Some(target.clone()), vec![file.clone()], String::new());
    }

    /// Birden çok dosyayı salt-okunur çiz (commit detayı, PR, stash).
    pub fn show_files(&self, files: &[FileDiff], empty_text: &str) {
        self.force.set(false);
        if files.is_empty() {
            self.show_placeholder(empty_text);
            return;
        }
        self.render(None, files.to_vec(), empty_text.to_string());
    }

    fn render(&self, target: Option<DiffTarget>, files: Vec<FileDiff>, empty_text: String) {
        self.clear();
        let look = self.look(target.as_ref());
        let lines: usize = files
            .iter()
            .flat_map(|f| &f.hunks)
            .map(|h| h.lines.len())
            .sum();
        let hunks: usize = files.iter().map(|f| f.hunks.len()).sum();
        let limit = self.ctx.prefs().big_diff_lines.max(200);
        *self.last.borrow_mut() = Some((target.clone(), files.clone(), empty_text));
        if !self.force.get() && (lines > limit || hunks > 400) {
            let card = GtkBox::new(Orientation::Vertical, 8);
            card.add_css_class("card");
            card.add_css_class("padded");
            card.set_margin_top(20);
            card.append(
                &Label::builder()
                    .label("Büyük değişiklik")
                    .xalign(0.0)
                    .css_classes(["title-4"])
                    .build(),
            );
            card.append(
                &Label::builder()
                    .label(format!(
                        "{} dosyada {} hunk, {} satır değişiklik var. Arayüzü yavaşlatmamak için gizlendi.",
                        files.len(),
                        hunks,
                        lines
                    ))
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["dim-label"])
                    .build(),
            );
            for f in files.iter().take(50) {
                let n: usize = f.hunks.iter().map(|h| h.lines.len()).sum();
                card.append(
                    &Label::builder()
                        .label(format!("{}  ·  {n} satır", f.new_path))
                        .xalign(0.0)
                        .css_classes(["file-path"])
                        .build(),
                );
            }
            let show = Button::builder()
                .label("Yine de göster")
                .halign(Align::Start)
                .css_classes(["suggested-action"])
                .build();
            let v = self.clone();
            show.connect_clicked(move |_| {
                v.force.set(true);
                let last = v.last.borrow().clone();
                if let Some((t, f, e)) = last {
                    v.render(t, f, e);
                }
            });
            card.append(&show);
            self.host.append(&card);
            return;
        }
        if target.is_some() && !look.ops {
            self.host.append(
                &Label::builder()
                    .label("Boşluk farkları gizli (Tercihler) — hunk ve satır işlemleri bu kipte kapalı.")
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["dim-label", "caption"])
                    .build(),
            );
        }
        let many = files.len() > 1;
        for f in &files {
            self.append_file(target.as_ref(), f, look, many);
        }
    }

    fn append_file(&self, target: Option<&DiffTarget>, file: &FileDiff, look: Look, title: bool) {
        if title {
            let t = match file.kind {
                ChangeKind::New => format!("{}  (yeni dosya)", file.new_path),
                ChangeKind::Deleted => format!(
                    "{}  (silindi)",
                    file.old_path
                        .clone()
                        .unwrap_or_else(|| file.new_path.clone())
                ),
                ChangeKind::Renamed => format!(
                    "{} → {}",
                    file.old_path.clone().unwrap_or_default(),
                    file.new_path
                ),
                _ => file.new_path.clone(),
            };
            self.host.append(
                &Label::builder()
                    .label(&t)
                    .xalign(0.0)
                    .css_classes(["diff-file-title"])
                    .ellipsize(gtk4::pango::EllipsizeMode::Middle)
                    .build(),
            );
        } else if file.kind == ChangeKind::Renamed {
            self.host.append(
                &Label::builder()
                    .label(format!(
                        "yeniden adlandırıldı: {} → {}",
                        file.old_path.clone().unwrap_or_default(),
                        file.new_path
                    ))
                    .xalign(0.0)
                    .css_classes(["dim-label", "caption"])
                    .build(),
            );
        }
        if file.binary {
            self.host.append(
                &Label::builder()
                    .label("İkili (binary) dosya — içerik gösterilemez")
                    .xalign(0.0)
                    .css_classes(["dim-label"])
                    .build(),
            );
            return;
        }
        if file.hunks.is_empty() {
            self.host.append(
                &Label::builder()
                    .label("İçerik değişikliği yok (boş dosya ya da yalnızca kip değişimi)")
                    .xalign(0.0)
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
        for (hi, h) in file.hunks.iter().enumerate() {
            self.host.append(&self.hunk_card(target, file, hi, h, look));
        }
    }

    fn run_op(&self, op: Op, file: FileDiff, hunks: Vec<usize>, lines: Vec<(usize, usize)>) {
        let ctx = self.ctx.clone();
        let go = move || {
            let repo = ctx.repo_or_err();
            let (file, hunks, lines) = (file.clone(), hunks.clone(), lines.clone());
            ctx.spawn(move || {
                use branch_core::stage::*;
                let r = repo.and_then(|repo| match (op, lines.is_empty()) {
                    (Op::Stage, true) => stage_hunks(&repo, &file, &hunks),
                    (Op::Stage, false) => stage_lines(&repo, &file, &lines),
                    (Op::Unstage, true) => unstage_hunks(&repo, &file, &hunks),
                    (Op::Unstage, false) => unstage_lines(&repo, &file, &lines),
                    (Op::Discard, true) => discard_hunks(&repo, &file, &hunks),
                    (Op::Discard, false) => discard_lines(&repo, &file, &lines),
                });
                AppEvent::op_event(
                    match op {
                        Op::Stage => "aşamalama",
                        Op::Unstage => "aşamadan çıkarma",
                        Op::Discard => "geri atma",
                    },
                    r,
                )
            });
        };
        if op == Op::Discard {
            dialogs::confirm_destructive(
                self.ctx.parent().as_ref(),
                "Değişikliği geri at",
                "Seçili değişiklik çalışma dizininden silinecek. İşlem geçmişinden geri getirilebilir.",
                "Geri at",
                go,
            );
        } else {
            go();
        }
    }

    fn text_view(&self, look: Look) -> TextView {
        let view = TextView::builder()
            .monospace(true)
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(if look.wrap {
                WrapMode::WordChar
            } else {
                WrapMode::None
            })
            .top_margin(2)
            .bottom_margin(4)
            .hexpand(true)
            .build();
        view.add_css_class("diff-text");
        // Sekme genişliği: boşluk karakterinin piksel genişliği × N.
        let space = view.create_pango_layout(Some(" ")).pixel_size().0.max(1);
        let mut tabs = gtk4::pango::TabArray::new(1, true);
        tabs.set_tab(0, gtk4::pango::TabAlign::Left, space * look.tab as i32);
        view.set_tabs(&tabs);
        view
    }

    /// Tek hunk kartı: eylem çubuğu + renkli satırlar + satır seçimi.
    fn hunk_card(
        &self,
        target: Option<&DiffTarget>,
        file: &FileDiff,
        hi: usize,
        h: &Hunk,
        look: Look,
    ) -> GtkBox {
        let card = GtkBox::new(Orientation::Vertical, 0);
        card.add_css_class("hunk-card");

        let bar = GtkBox::new(Orientation::Horizontal, 6);
        bar.add_css_class("hunk-bar");
        let plus = h.lines.iter().filter(|l| l.origin == '+').count();
        let minus = h.lines.iter().filter(|l| l.origin == '-').count();
        bar.append(
            &Label::builder()
                .label(h.header.trim())
                .css_classes(["hunk-header", "monospace"])
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build(),
        );
        bar.append(
            &Label::builder()
                .label(format!("+{plus}"))
                .css_classes(["stat-add"])
                .build(),
        );
        bar.append(
            &Label::builder()
                .label(format!("−{minus}"))
                .css_classes(["stat-del"])
                .build(),
        );

        let selected: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
        let mut line_btns: Vec<(Button, &'static str)> = Vec::new();
        let ops = look.ops.then_some(target).flatten();

        if let Some(target) = ops {
            let staged = matches!(target, DiffTarget::Staged(_));
            let hunk_ops: &[(Op, &str, &str)] = if staged {
                &[(Op::Unstage, "Hunk'u çıkar", "flat")]
            } else {
                &[
                    (Op::Discard, "Hunk'u geri at", "danger"),
                    (Op::Stage, "Hunk'u aşamala", "flat"),
                ]
            };
            let line_ops: &[(Op, &'static str)] = if staged {
                &[(Op::Unstage, "çıkar")]
            } else {
                &[(Op::Discard, "geri at"), (Op::Stage, "aşamala")]
            };
            if !look.split {
                for &(op, verb) in line_ops {
                    let b = Button::builder()
                        .label(format!("Seçili satırları {verb}"))
                        .css_classes(["flat"])
                        .visible(false)
                        .build();
                    let v = self.clone();
                    let f = file.clone();
                    let sel = selected.clone();
                    b.connect_clicked(move |_| {
                        let lines: Vec<(usize, usize)> =
                            sel.borrow().iter().map(|&li| (hi, li)).collect();
                        v.run_op(op, f.clone(), Vec::new(), lines);
                    });
                    bar.append(&b);
                    line_btns.push((b, verb));
                }
            }
            for &(op, label, css) in hunk_ops {
                let b = Button::builder()
                    .label(label)
                    .css_classes(["flat", css])
                    .build();
                let v = self.clone();
                let f = file.clone();
                b.connect_clicked(move |_| v.run_op(op, f.clone(), vec![hi], Vec::new()));
                bar.append(&b);
            }
        }
        card.append(&bar);

        if look.split {
            let (left, right) = split_buffers(h, look.numbers);
            let row = GtkBox::new(Orientation::Horizontal, 0);
            row.set_homogeneous(true);
            for buf in [left, right] {
                let v = self.text_view(look);
                v.set_buffer(Some(&buf));
                row.append(&v);
            }
            card.append(&row);
            return card;
        }

        let view = self.text_view(look);
        let buffer = colored_buffer(h, look.numbers);
        view.set_buffer(Some(&buffer));

        if ops.is_some() {
            view.set_tooltip_text(Some("Satır seçmek için + / − satırlarına tıklayın"));
            if let Some(sel_tag) = buffer.tag_table().lookup("sel") {
                let gesture = gtk4::GestureClick::new();
                // TextView kendi seçim hareketini talep etmeden önce yakala.
                gesture.set_propagation_phase(gtk4::PropagationPhase::Capture);
                let view_g = view.clone();
                let lines: Vec<char> = h.lines.iter().map(|l| l.origin).collect();
                gesture.connect_released(move |g, _n, x, y| {
                    g.set_state(gtk4::EventSequenceState::Claimed);
                    let (bx, by) = view_g.window_to_buffer_coords(
                        gtk4::TextWindowType::Widget,
                        x as i32,
                        y as i32,
                    );
                    let Some(iter) = view_g.iter_at_location(bx, by) else {
                        return;
                    };
                    let li = iter.line() as usize;
                    // Yalnız eklenen/silinen satırlar seçilebilir.
                    if !matches!(lines.get(li), Some('+') | Some('-')) {
                        return;
                    }
                    let mut sel = selected.borrow_mut();
                    if let Some(pos) = sel.iter().position(|&i| i == li) {
                        sel.remove(pos);
                        line_tag(&buffer, &sel_tag, li, false);
                    } else {
                        sel.push(li);
                        line_tag(&buffer, &sel_tag, li, true);
                    }
                    let n = sel.len();
                    for (b, verb) in &line_btns {
                        b.set_visible(n > 0);
                        b.set_label(&format!("{n} satırı {verb}"));
                    }
                });
                view.add_controller(gesture);
            }
        }
        card.append(&view);
        card
    }
}

fn line_tag(buffer: &TextBuffer, tag: &TextTag, li: usize, apply: bool) {
    let Some(start) = buffer.iter_at_line(li as i32) else {
        return;
    };
    let mut end = start;
    end.forward_line();
    if apply {
        buffer.apply_tag(tag, &start, &end);
    } else {
        buffer.remove_tag(tag, &start, &end);
    }
}

fn tag_table() -> TextTagTable {
    let table = TextTagTable::new();
    let add = TextTag::builder()
        .name("add")
        .paragraph_background_rgba(&RGBA::new(0.18, 0.64, 0.31, 0.16))
        .foreground_rgba(&RGBA::new(0.10, 0.55, 0.22, 1.0))
        .build();
    let del = TextTag::builder()
        .name("del")
        .paragraph_background_rgba(&RGBA::new(0.85, 0.22, 0.25, 0.14))
        .foreground_rgba(&RGBA::new(0.78, 0.18, 0.20, 1.0))
        .build();
    let pad = TextTag::builder()
        .name("pad")
        .paragraph_background_rgba(&RGBA::new(0.5, 0.5, 0.5, 0.08))
        .build();
    let num = TextTag::builder()
        .name("num")
        .foreground_rgba(&RGBA::new(0.5, 0.5, 0.5, 0.9))
        .build();
    let sel = TextTag::builder()
        .name("sel")
        .paragraph_background_rgba(&RGBA::new(0.95, 0.75, 0.20, 0.45))
        .build();
    for t in [&add, &del, &pad, &num, &sel] {
        table.add(t);
    }
    table
}

/// Birleşik görünüm: satır i = hunk satırı i.
fn colored_buffer(h: &Hunk, numbers: bool) -> TextBuffer {
    let buffer = TextBuffer::new(Some(&tag_table()));
    let mut it = buffer.iter_at_offset(0);
    let n = h.lines.len();
    for (i, l) in h.lines.iter().enumerate() {
        let start_mark = buffer.create_mark(None, &it, true);
        if numbers {
            let nums = format!(
                "{:>5} {:>5} ",
                l.old_no.map(|n| n.to_string()).unwrap_or_default(),
                l.new_no.map(|n| n.to_string()).unwrap_or_default()
            );
            buffer.insert(&mut it, &nums);
        }
        let num_end = buffer.create_mark(None, &it, true);
        buffer.insert(
            &mut it,
            &format!("{}{}", l.origin, l.content.trim_end_matches('\n')),
        );
        if i + 1 < n {
            buffer.insert(&mut it, "\n");
        }
        let start = buffer.iter_at_mark(&start_mark);
        let mid = buffer.iter_at_mark(&num_end);
        buffer.apply_tag_by_name("num", &start, &mid);
        match l.origin {
            '+' => buffer.apply_tag_by_name("add", &start, &it),
            '-' => buffer.apply_tag_by_name("del", &start, &it),
            _ => {}
        }
        buffer.delete_mark(&start_mark);
        buffer.delete_mark(&num_end);
    }
    buffer
}

/// Yan yana görünüm: ardışık silme/ekleme blokları satır satır eşleştirilir.
fn split_buffers(h: &Hunk, numbers: bool) -> (TextBuffer, TextBuffer) {
    // (sol, sağ) satır çiftleri: (numara, metin, etiket)
    type Side = Option<(Option<u32>, String)>;
    let mut rows: Vec<(Side, Side)> = Vec::new();
    let mut i = 0;
    let lines = &h.lines;
    while i < lines.len() {
        let l = &lines[i];
        match l.origin {
            '-' | '+' => {
                let mut dels = Vec::new();
                while i < lines.len() && lines[i].origin == '-' {
                    dels.push(&lines[i]);
                    i += 1;
                }
                let mut adds = Vec::new();
                while i < lines.len() && lines[i].origin == '+' {
                    adds.push(&lines[i]);
                    i += 1;
                }
                for k in 0..dels.len().max(adds.len()) {
                    rows.push((
                        dels.get(k)
                            .map(|d| (d.old_no, d.content.trim_end_matches('\n').to_string())),
                        adds.get(k)
                            .map(|a| (a.new_no, a.content.trim_end_matches('\n').to_string())),
                    ));
                }
            }
            '\\' => i += 1,
            _ => {
                let t = l.content.trim_end_matches('\n').to_string();
                rows.push((Some((l.old_no, t.clone())), Some((l.new_no, t))));
                i += 1;
            }
        }
    }
    let make = |left: bool| {
        let buffer = TextBuffer::new(Some(&tag_table()));
        let mut it = buffer.iter_at_offset(0);
        let n = rows.len();
        for (k, (l, r)) in rows.iter().enumerate() {
            let side = if left { l } else { r };
            let other = if left { r } else { l };
            let start_mark = buffer.create_mark(None, &it, true);
            match side {
                Some((no, text)) => {
                    if numbers {
                        buffer.insert(
                            &mut it,
                            &format!("{:>5} ", no.map(|n| n.to_string()).unwrap_or_default()),
                        );
                    }
                    let num_end = buffer.create_mark(None, &it, true);
                    buffer.insert(&mut it, text);
                    let s = buffer.iter_at_mark(&start_mark);
                    let m = buffer.iter_at_mark(&num_end);
                    buffer.apply_tag_by_name("num", &s, &m);
                    buffer.delete_mark(&num_end);
                    // Karşı taraf farklıysa (ya da yoksa) bu satır değişmiş.
                    let changed = other.as_ref().map(|o| o.1 != *text).unwrap_or(true);
                    if changed {
                        let s = buffer.iter_at_mark(&start_mark);
                        buffer.apply_tag_by_name(if left { "del" } else { "add" }, &s, &it);
                    }
                }
                None => {
                    buffer.insert(&mut it, " ");
                    let s = buffer.iter_at_mark(&start_mark);
                    buffer.apply_tag_by_name("pad", &s, &it);
                }
            }
            buffer.delete_mark(&start_mark);
            if k + 1 < n {
                buffer.insert(&mut it, "\n");
            }
        }
        buffer
    };
    (make(true), make(false))
}
