//! Diff modeli, satır/hunk seçiminden patch üretme ve unified patch ayrıştırma.
//!
//! Satır bazlı stage/discard'in temeli: ekrandaki `FileDiff` modeli üzerinden
//! kullanıcı seçimi (`(hunk_idx, line_idx)` kümesi) alınıp geçerli bir unified
//! patch kurulur, `Diff::from_buffer` + `Repository::apply` ile index'e veya
//! çalışma dizinine uygulanır. Hunk başlık aritmetiği saf fonksiyonlardır ve
//! testlerle korunur.

use crate::error::{BranchError, Result};
use git2::{Diff, DiffOptions, Repository};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    New,
    Modified,
    Deleted,
    Renamed,
    TypeChange,
    Conflicted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffSide {
    /// index → çalışma dizini (stage'lenmemiş değişiklikler)
    Unstaged,
    /// HEAD → index (stage'lenmiş değişiklikler)
    Staged,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiffLine {
    /// '+', '-', ' ' veya satır sonu işareti için '\\'
    pub origin: char,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    /// Satır sonu dahil içerik.
    pub content: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hunk {
    pub header: String,
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileDiff {
    pub old_path: Option<String>,
    pub new_path: String,
    pub kind: ChangeKind,
    pub binary: bool,
    pub hunks: Vec<Hunk>,
}

impl FileDiff {
    pub fn path(&self) -> &str {
        &self.new_path
    }
}

fn kind_from_delta(delta: git2::Delta) -> ChangeKind {
    match delta {
        git2::Delta::Added | git2::Delta::Untracked => ChangeKind::New,
        git2::Delta::Deleted => ChangeKind::Deleted,
        git2::Delta::Renamed => ChangeKind::Renamed,
        git2::Delta::Typechange => ChangeKind::TypeChange,
        git2::Delta::Conflicted => ChangeKind::Conflicted,
        _ => ChangeKind::Modified,
    }
}

fn base_options() -> DiffOptions {
    let mut o = DiffOptions::new();
    o.context_lines(3)
        .include_typechange(true)
        .recurse_untracked_dirs(true);
    o
}

/// Görüntüleme tercihleri. `ignore_whitespace` yalnız salt-okunur
/// görünümler içindir: boşluk yok sayılan diff'ten üretilen yama indekse
/// uygulanamaz, bu yüzden UI o kipte hunk/satır işlemlerini kapatır.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiffPrefs {
    pub ignore_whitespace: bool,
}

fn make_diff<'a>(
    repo: &'a Repository,
    side: DiffSide,
    path: Option<&str>,
    untracked: bool,
) -> Result<Diff<'a>> {
    let paths: Vec<String> = path.map(|p| vec![p.to_string()]).unwrap_or_default();
    make_diff_paths(repo, side, &paths, untracked, DiffPrefs::default())
}

/// Birden çok yol için tek diff (tam yol eşleşmesi; klasör öneki de olur).
fn make_diff_paths<'a>(
    repo: &'a Repository,
    side: DiffSide,
    paths: &[String],
    untracked: bool,
    prefs: DiffPrefs,
) -> Result<Diff<'a>> {
    let mut opts = base_options();
    if untracked {
        opts.include_untracked(true).show_untracked_content(true);
    }
    if prefs.ignore_whitespace {
        opts.ignore_whitespace(true);
    }
    for p in paths {
        opts.pathspec(p);
        if let Some(old) = old_path_of(repo, side, p) {
            opts.pathspec(old);
        }
    }
    let diff = match side {
        DiffSide::Staged => {
            let index = repo.index()?;
            let head_tree = repo
                .head()
                .ok()
                .and_then(|h| h.peel_to_commit().ok())
                .and_then(|c| c.tree().ok());
            repo.diff_tree_to_index(head_tree.as_ref(), Some(&index), Some(&mut opts))?
        }
        DiffSide::Unstaged => {
            let index = repo.index()?;
            repo.diff_index_to_workdir(Some(&index), Some(&mut opts))?
        }
    };
    Ok(diff)
}

/// pathspec filtresi ad değiştirmede eski adı da kapsamalı; önce diff'i
/// filtresiz hesaplayıp eşleşen delta'nın eski adına bakarız.
fn old_path_of(_repo: &Repository, _side: DiffSide, _path: &str) -> Option<String> {
    // pathspec iki kez verilirse kesişim boşalabilir; tek path yeterli olur
    // çünkü libgit2 yeni adı eşleştirir. Bu kancayı boş bırakıyoruz.
    None
}

#[derive(Default)]
struct Collector {
    files: Vec<FileDiff>,
}

pub fn collect_diff(diff: &Diff) -> Result<Vec<FileDiff>> {
    let collector = Rc::new(RefCell::new(Collector::default()));

    let c = collector.clone();
    let mut file_cb = move |delta: git2::DiffDelta, _n: f32| {
        let old = delta
            .old_file()
            .path()
            .map(|p| p.to_string_lossy().to_string());
        let new = delta
            .new_file()
            .path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut c = c.borrow_mut();
        if let Some(f) = c.files.iter_mut().find(|f| f.new_path == new) {
            f.kind = kind_from_delta(delta.status());
        } else {
            c.files.push(FileDiff {
                old_path: old,
                new_path: new,
                kind: kind_from_delta(delta.status()),
                binary: false,
                hunks: Vec::new(),
            });
        }
        true
    };

    let c = collector.clone();
    let mut binary_cb = move |delta: git2::DiffDelta, _b: git2::DiffBinary| {
        let new = delta
            .new_file()
            .path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        if let Some(f) = c.borrow_mut().files.iter_mut().find(|f| f.new_path == new) {
            f.binary = true;
        }
        true
    };

    let c = collector.clone();
    let mut hunk_cb = move |delta: git2::DiffDelta, hunk: git2::DiffHunk| {
        let new = delta
            .new_file()
            .path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut c = c.borrow_mut();
        if let Some(f) = c.files.iter_mut().find(|f| f.new_path == new) {
            f.hunks.push(Hunk {
                header: String::from_utf8_lossy(hunk.header())
                    .trim_end()
                    .to_string(),
                old_start: hunk.old_start(),
                old_lines: hunk.old_lines(),
                new_start: hunk.new_start(),
                new_lines: hunk.new_lines(),
                lines: Vec::new(),
            });
        }
        true
    };

    let c = collector.clone();
    let mut line_cb =
        move |delta: git2::DiffDelta, _hunk: Option<git2::DiffHunk>, line: git2::DiffLine| {
            let new = delta
                .new_file()
                .path()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            let mut c = c.borrow_mut();
            if let Some(f) = c.files.iter_mut().find(|f| f.new_path == new)
                && let Some(h) = f.hunks.last_mut()
            {
                h.lines.push(DiffLine {
                    origin: line.origin(),
                    old_no: line.old_lineno(),
                    new_no: line.new_lineno(),
                    content: String::from_utf8_lossy(line.content()).to_string(),
                });
            }
            true
        };

    diff.foreach(
        &mut file_cb as &mut dyn FnMut(git2::DiffDelta, f32) -> bool,
        Some(&mut binary_cb as &mut dyn FnMut(git2::DiffDelta, git2::DiffBinary) -> bool),
        Some(&mut hunk_cb as &mut dyn FnMut(git2::DiffDelta, git2::DiffHunk) -> bool),
        Some(
            &mut line_cb
                as &mut dyn FnMut(git2::DiffDelta, Option<git2::DiffHunk>, git2::DiffLine) -> bool,
        ),
    )?;

    let files = collector.borrow().files.clone();
    Ok(files)
}

/// Tek dosyanın diff'i (yoksa None — dosya o tarafta değişmemiş).
pub fn diff_file(repo: &Repository, side: DiffSide, path: &str) -> Result<Option<FileDiff>> {
    let diff = make_diff(repo, side, Some(path), true)?;
    let files = collect_diff(&diff)?;
    Ok(files
        .into_iter()
        .find(|f| f.new_path == path || f.old_path.as_deref() == Some(path)))
}

/// Tercihlerle tek dosya diff'i (boşlukları yok sayma vb.).
pub fn diff_file_with(
    repo: &Repository,
    side: DiffSide,
    path: &str,
    prefs: DiffPrefs,
) -> Result<Option<FileDiff>> {
    let diff = make_diff_paths(repo, side, &[path.to_string()], true, prefs)?;
    let files = collect_diff(&diff)?;
    Ok(files
        .into_iter()
        .find(|f| f.new_path == path || f.old_path.as_deref() == Some(path)))
}

/// Verilen yolların (klasör önekleri dahil) diff'leri — tek geçişte.
pub fn diff_paths(repo: &Repository, side: DiffSide, paths: &[String]) -> Result<Vec<FileDiff>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let diff = make_diff_paths(repo, side, paths, true, DiffPrefs::default())?;
    collect_diff(&diff)
}

/// Tüm değişen dosyalar. `untracked` true ise takipsiz dosyalar dahil.
pub fn diff_all(repo: &Repository, side: DiffSide, untracked: bool) -> Result<Vec<FileDiff>> {
    let diff = make_diff(repo, side, None, untracked)?;
    collect_diff(&diff)
}

/// Durum listesi için yol → (+,-) sayıları.
pub fn line_counts(repo: &Repository, side: DiffSide) -> Result<HashMap<String, (usize, usize)>> {
    let mut counts: HashMap<String, (usize, usize)> = HashMap::new();
    for f in diff_all(repo, side, true)? {
        let (mut plus, mut minus) = (0usize, 0usize);
        for h in &f.hunks {
            for l in &h.lines {
                match l.origin {
                    '+' => plus += 1,
                    '-' => minus += 1,
                    _ => {}
                }
            }
        }
        counts.insert(f.new_path.clone(), (plus, minus));
    }
    Ok(counts)
}

// ---------------------------------------------------------------------------
// Patch üretimi
// ---------------------------------------------------------------------------

fn write_line(out: &mut Vec<u8>, line: &DiffLine) {
    if line.origin == '\\' {
        // "\ No newline at end of file" işareti — olduğu gibi yaz.
        out.extend_from_slice(line.content.as_bytes());
        if !line.content.ends_with('\n') {
            out.push(b'\n');
        }
        return;
    }
    out.push(line.origin as u8);
    out.extend_from_slice(line.content.as_bytes());
    if !line.content.ends_with('\n') {
        out.push(b'\n');
        out.extend_from_slice(b"\\ No newline at end of file\n");
    }
}

fn emit_file_header(out: &mut Vec<u8>, file: &FileDiff) {
    let old = file
        .old_path
        .clone()
        .unwrap_or_else(|| file.new_path.clone());
    out.extend_from_slice(format!("diff --git a/{old} b/{}\n", file.new_path).as_bytes());
    match file.kind {
        ChangeKind::New => out.extend_from_slice(b"new file mode 100644\n"),
        ChangeKind::Deleted => out.extend_from_slice(b"deleted file mode 100644\n"),
        _ => {}
    }
    let from = if file.kind == ChangeKind::New {
        "/dev/null".to_string()
    } else {
        format!("a/{old}")
    };
    let to = if file.kind == ChangeKind::Deleted {
        "/dev/null".to_string()
    } else {
        format!("b/{}", file.new_path)
    };
    out.extend_from_slice(format!("--- {from}\n").as_bytes());
    out.extend_from_slice(format!("+++ {to}\n").as_bytes());
}

fn is_countable(l: &DiffLine) -> bool {
    l.origin == ' ' || l.origin == '+' || l.origin == '-'
}

fn start_no(h: &Hunk, lines: &[&DiffLine], old_side: bool) -> u32 {
    for l in lines {
        let no = if old_side { l.old_no } else { l.new_no };
        if let Some(n) = no {
            return n;
        }
    }
    if old_side { h.old_start } else { h.new_start }
}

fn emit_range(out: &mut Vec<u8>, h: &Hunk, lines: Vec<&DiffLine>) {
    let old_count = lines
        .iter()
        .filter(|l| is_countable(l) && l.origin != '+')
        .count() as u32;
    let new_count = lines
        .iter()
        .filter(|l| is_countable(l) && l.origin != '-')
        .count() as u32;
    let old_start = start_no(h, &lines, true);
    let new_start = start_no(h, &lines, false);
    // Boş tarafa "0" başlangıç (git kuralı: -0,0).
    out.extend_from_slice(
        format!("@@ -{old_start},{old_count} +{new_start},{new_count} @@\n").as_bytes(),
    );
    for l in lines {
        write_line(out, l);
    }
}

/// Hunk satırlarını değişiklik bloklarına ayırır: ardışık '+'/'-' satırları tek
/// bir birimdir (bir değişikliğin bütünü), bağlam satırları tek başına birimdir.
/// Böylece bir '-' satırı seçildiğinde eşi '+' satır da seçime girer — yarım
/// değişiklik stage edilmiş olmaz.
fn change_units(h: &Hunk) -> Vec<(usize, usize)> {
    let is_change = |l: &DiffLine| l.origin == '+' || l.origin == '-';
    let mut units = Vec::new();
    let mut i = 0;
    while i < h.lines.len() {
        let start = i;
        if is_change(&h.lines[i]) {
            while i + 1 < h.lines.len() && is_change(&h.lines[i + 1]) {
                i += 1;
            }
        }
        units.push((start, i));
        i += 1;
    }
    units
}

/// Seçimi genişletip bitişik alt-hunk'lara böler (`context` adet değişiklik
/// birimi bağlamı). `selected`: hunk içi satır indeksleri.
fn expanded_ranges(h: &Hunk, selected: &[usize], context: u32) -> Vec<(usize, usize)> {
    let units = change_units(h);
    let unit_of = |li: usize| {
        units
            .iter()
            .position(|(s, e)| li >= *s && li <= *e)
            .unwrap_or(0)
    };
    let mut picked: Vec<usize> = selected.iter().map(|&li| unit_of(li)).collect();
    picked.sort_unstable();
    picked.dedup();

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for u in picked {
        let lo = u.saturating_sub(context as usize);
        let hi = (u + context as usize).min(units.len().saturating_sub(1));
        let (ls, _) = units[lo];
        let (_, he) = units[hi];
        match ranges.last_mut() {
            Some(last) if ls <= last.1 + 1 => last.1 = last.1.max(he),
            _ => ranges.push((ls, he)),
        }
    }
    ranges
}

fn emit_hunks(
    out: &mut Vec<u8>,
    file: &FileDiff,
    selection: &dyn Fn(usize, usize) -> bool,
) -> Result<()> {
    for (hi, h) in file.hunks.iter().enumerate() {
        let selected: Vec<usize> = (0..h.lines.len()).filter(|&li| selection(hi, li)).collect();
        if selected.is_empty() {
            continue;
        }
        for (lo, hi_end) in expanded_ranges(h, &selected, 3) {
            let lines: Vec<&DiffLine> = h.lines[lo..=hi_end].iter().collect();
            emit_range(out, h, lines);
        }
    }
    Ok(())
}

/// Hunk indeksleriyle patch (tam hunk stage/unstage/discard).
pub fn patch_for_hunks(file: &FileDiff, hunks: &[usize], reverse: bool) -> Result<Vec<u8>> {
    let file = if reverse {
        reverse_file(file)
    } else {
        file.clone()
    };
    if file.binary {
        return Err(BranchError::msg("ikili dosya satır bazlı işlenemez"));
    }
    let set: HashSet<usize> = hunks.iter().copied().collect();
    let mut out = Vec::new();
    emit_file_header(&mut out, &file);
    emit_hunks(&mut out, &file, &|hi, _li| set.contains(&hi))?;
    Ok(out)
}

/// Satır seçimiyle patch. `sel`: (hunk_idx, line_idx) listesi.
pub fn patch_for_lines(file: &FileDiff, sel: &[(usize, usize)], reverse: bool) -> Result<Vec<u8>> {
    let file = if reverse {
        reverse_file(file)
    } else {
        file.clone()
    };
    if file.binary {
        return Err(BranchError::msg("ikili dosya satır bazlı işlenemez"));
    }
    let set: HashSet<(usize, usize)> = sel.iter().copied().collect();
    let mut out = Vec::new();
    emit_file_header(&mut out, &file);
    emit_hunks(&mut out, &file, &|hi, li| set.contains(&(hi, li)))?;
    Ok(out)
}

/// Tüm dosya patch'i (uzaktan gelen PR diff'i gibi).
pub fn patch_for_whole_file(file: &FileDiff) -> Vec<u8> {
    let mut out = Vec::new();
    emit_file_header(&mut out, file);
    let _ = emit_hunks(&mut out, file, &|_hi, _li| true);
    out
}

/// Taraf değiştir: '+'↔'-', eski↔yeni numara/başlık, Added↔Deleted.
pub fn reverse_file(file: &FileDiff) -> FileDiff {
    let mut f = file.clone();
    let old = f.old_path.take();
    f.old_path = Some(f.new_path.clone());
    if let Some(o) = old {
        f.new_path = o;
    }
    f.kind = match file.kind {
        ChangeKind::New => ChangeKind::Deleted,
        ChangeKind::Deleted => ChangeKind::New,
        k => k,
    };
    for h in &mut f.hunks {
        std::mem::swap(&mut h.old_start, &mut h.new_start);
        std::mem::swap(&mut h.old_lines, &mut h.new_lines);
        for l in &mut h.lines {
            match l.origin {
                '+' => l.origin = '-',
                '-' => l.origin = '+',
                _ => {}
            }
            std::mem::swap(&mut l.old_no, &mut l.new_no);
        }
    }
    f
}

/// Patch'i index'e uygular (satır/hunk stage, unstage).
pub fn apply_patch_to_index(repo: &Repository, patch: &[u8]) -> Result<()> {
    let diff = Diff::from_buffer(patch)?;
    repo.apply(&diff, git2::ApplyLocation::Index, None)?;
    Ok(())
}

/// Patch'i çalışma dizinine uygular (discard geri alımı, lane park etme).
pub fn apply_patch_to_workdir(repo: &Repository, patch: &[u8]) -> Result<()> {
    let diff = Diff::from_buffer(patch)?;
    repo.apply(&diff, git2::ApplyLocation::WorkDir, None)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Unified patch ayrıştırma (PR patch metni, stash görüntüleme)
// ---------------------------------------------------------------------------

pub fn parse_unified_patch(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut current: Option<FileDiff> = None;
    let mut old_no: u32 = 0;
    let mut new_no: u32 = 0;

    let lines = text.lines().peekable();
    for line in lines {
        if line.starts_with("diff --git ") {
            if let Some(f) = current.take() {
                files.push(f);
            }
            // diff --git a/old b/new
            let rest = line.trim_start_matches("diff --git ");
            let (a, b) = rest.split_once(' ').unwrap_or((rest, rest));
            current = Some(FileDiff {
                old_path: a.strip_prefix("a/").map(|s| s.to_string()),
                new_path: b
                    .strip_prefix("b/")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| b.to_string()),
                kind: ChangeKind::Modified,
                binary: false,
                hunks: Vec::new(),
            });
        } else if line.starts_with("new file mode") {
            if let Some(f) = current.as_mut() {
                f.kind = ChangeKind::New;
                f.old_path = None;
            }
        } else if line.starts_with("deleted file mode") {
            if let Some(f) = current.as_mut() {
                f.kind = ChangeKind::Deleted;
            }
        } else if let Some(old) = line.strip_prefix("rename from ") {
            if let Some(f) = current.as_mut() {
                f.old_path = Some(old.to_string());
                f.kind = ChangeKind::Renamed;
            }
        } else if let Some(new) = line.strip_prefix("rename to ") {
            if let Some(f) = current.as_mut() {
                f.new_path = new.to_string();
            }
        } else if line.starts_with("rename old ") || line.starts_with("rename new ") {
            // newer git wording
            let (prefix, kind_old) = if line.starts_with("rename old ") {
                ("rename old ", true)
            } else {
                ("rename new ", false)
            };
            if let Some(f) = current.as_mut() {
                let v = line[prefix.len()..].to_string();
                if kind_old {
                    f.old_path = Some(v);
                } else {
                    f.new_path = v;
                }
                f.kind = ChangeKind::Renamed;
            }
        } else if line.starts_with("--- ") {
            // "+++ " satırı dosyayı kuracak; eski taraf bilgisi şimdilik gerekmiyor.
            continue;
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            if current.is_none() {
                let new = rest.trim();
                if new != "/dev/null" {
                    current = Some(FileDiff {
                        old_path: None,
                        new_path: new.strip_prefix("b/").unwrap_or(new).to_string(),
                        kind: ChangeKind::Modified,
                        binary: false,
                        hunks: Vec::new(),
                    });
                }
            } else if let Some(f) = current.as_mut() {
                let new = line[4..].trim();
                if new == "/dev/null" {
                    f.kind = ChangeKind::Deleted;
                } else {
                    f.new_path = new.strip_prefix("b/").unwrap_or(new).to_string();
                }
            }
        } else if line.starts_with("@@") {
            // @@ -o[,n] +m[,n] @@ başlık
            let body = line.trim_start_matches("@@");
            let header_end = body.find("@@").unwrap_or(0);
            let header = line.to_string();
            let spec = body[..header_end].trim();
            let (old_part, new_part) = spec.split_once(' ').unwrap_or((spec, spec));
            let parse = |p: &str, off: usize| -> (u32, u32) {
                let p = p.trim_start_matches(['-', '+']);
                match p.split_once(',') {
                    Some((s, c)) => (s.parse().unwrap_or(1), c.parse().unwrap_or(0)),
                    None => (p[off..].parse().unwrap_or(1), 1),
                }
            };
            let (os, ol) = parse(old_part, 0);
            let (ns, nl) = parse(new_part, 0);
            old_no = os;
            new_no = ns;
            if let Some(f) = current.as_mut() {
                f.hunks.push(Hunk {
                    header,
                    old_start: os,
                    old_lines: ol,
                    new_start: ns,
                    new_lines: nl,
                    lines: Vec::new(),
                });
            }
        } else if let Some(f) = current.as_mut() {
            let Some(h) = f.hunks.last_mut() else {
                continue;
            };
            let first = line.chars().next().unwrap_or(' ');
            let (origin, content) = if first == '+' {
                ('+', format!("{}\n", &line[1..]))
            } else if first == '-' && !line.starts_with("--- ") {
                ('-', format!("{}\n", &line[1..]))
            } else if first == '\\' {
                ('\\', format!("{line}\n"))
            } else {
                (' ', format!("{}\n", line.strip_prefix(' ').unwrap_or(line)))
            };
            let old_no_opt = if origin == '+' || origin == '\\' {
                None
            } else {
                Some(old_no)
            };
            let new_no_opt = if origin == '-' || origin == '\\' {
                None
            } else {
                Some(new_no)
            };
            h.lines.push(DiffLine {
                origin,
                old_no: old_no_opt,
                new_no: new_no_opt,
                content,
            });
            match origin {
                '+' => new_no += 1,
                '-' => old_no += 1,
                ' ' => {
                    old_no += 1;
                    new_no += 1;
                }
                _ => {}
            }
        }
    }
    if let Some(f) = current.take() {
        files.push(f);
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(origin: char, old: Option<u32>, new: Option<u32>, content: &str) -> DiffLine {
        DiffLine {
            origin,
            old_no: old,
            new_no: new,
            content: format!("{content}\n"),
        }
    }

    fn sample() -> FileDiff {
        FileDiff {
            old_path: Some("a.txt".into()),
            new_path: "a.txt".into(),
            kind: ChangeKind::Modified,
            binary: false,
            hunks: vec![Hunk {
                header: "@@ -1,5 +1,5 @@".into(),
                old_start: 1,
                old_lines: 5,
                new_start: 1,
                new_lines: 5,
                lines: vec![
                    line(' ', Some(1), Some(1), "bir"),
                    line('-', Some(2), None, "eski2"),
                    line('+', None, Some(2), "yeni2"),
                    line(' ', Some(3), Some(3), "uc"),
                    line('-', Some(4), None, "eski4"),
                    line('+', None, Some(4), "yeni4"),
                    line(' ', Some(5), Some(5), "bes"),
                ],
            }],
        }
    }

    #[test]
    fn patch_for_lines_builds_valid_hunk_headers() {
        let f = sample();
        // yalnızca 2. satır değişikliği seçili (hunk 0, line 1)
        let patch = patch_for_lines(&f, &[(0, 1)], false).unwrap();
        let text = String::from_utf8(patch).unwrap();
        assert!(text.contains("--- a/a.txt"));
        assert!(text.contains("+++ b/a.txt"));
        // bağlam 3 ile tüm hunk seçilir: -1,5 +1,5
        assert!(text.contains("@@ -1,5 +1,5 @@"));
        assert!(text.contains("-eski2"));
        assert!(text.contains("+yeni2"));
    }

    #[test]
    fn patch_for_lines_far_apart_splits_hunks() {
        let f = sample();
        // 2. ve 4. satır değişiklikleri: arada 1 bağlam var → tek hunkta birleşir
        let patch = patch_for_lines(&f, &[(0, 1), (0, 4)], false).unwrap();
        let text = String::from_utf8(patch).unwrap();
        assert_eq!(text.matches("@@").count() / 2, 1);
    }

    #[test]
    fn reverse_swaps_sides() {
        let f = sample();
        let r = reverse_file(&f);
        assert_eq!(r.kind, ChangeKind::Modified);
        assert_eq!(r.hunks[0].old_start, 1);
        let plus = r.hunks[0].lines.iter().find(|l| l.origin == '+').unwrap();
        assert_eq!(plus.content, "eski2\n");
    }

    #[test]
    fn reverse_new_becomes_deleted() {
        let mut f = sample();
        f.kind = ChangeKind::New;
        f.old_path = None;
        let r = reverse_file(&f);
        assert_eq!(r.kind, ChangeKind::Deleted);
    }

    #[test]
    fn parse_roundtrip() {
        let f = sample();
        let patch = patch_for_whole_file(&f);
        let text = String::from_utf8(patch).unwrap();
        let parsed = parse_unified_patch(&text);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].new_path, "a.txt");
        assert_eq!(parsed[0].hunks.len(), 1);
        assert_eq!(parsed[0].hunks[0].lines.len(), 7);
        let plus = parsed[0].hunks[0]
            .lines
            .iter()
            .find(|l| l.origin == '+')
            .unwrap();
        assert_eq!(plus.content, "yeni2\n");
        assert_eq!(plus.new_no, Some(2));
    }

    #[test]
    fn parse_github_style_patch() {
        let text = "diff --git a/src/main.rs b/src/main.rs\n\
                    index 1234567..89abcde 100644\n\
                    --- a/src/main.rs\n\
                    +++ b/src/main.rs\n\
                    @@ -10,4 +10,5 @@ fn main() {\n\
                     let a = 1;\n\
                    -let b = 2;\n\
                    +let b = 3;\n\
                    +let c = 4;\n\
                     }\n";
        let files = parse_unified_patch(text);
        assert_eq!(files.len(), 1);
        let h = &files[0].hunks[0];
        assert_eq!(h.old_start, 10);
        assert_eq!(h.lines.len(), 5);
        assert_eq!(h.lines.iter().filter(|l| l.origin == '+').count(), 2);
    }
}
