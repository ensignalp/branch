//! Stage/unstage ve discard işlemleri: dosya bazlı, hunk bazlı ve satır bazlı.
//!
//! Tüm mutasyonlar işlem günlüğüne geri-alma verisi yazar:
//! - stage/unstage → `IndexTree` (işlem öncesi indeks ağacı)
//! - discard      → `WorkdirPatch` (atılan değişikliği yeniden uygulayan patch)

use crate::diff::{self, DiffSide, FileDiff};
use crate::error::{BranchError, Result};
use crate::undo::{self, OpKind, UndoData};
use git2::Repository;
use git2::build::CheckoutBuilder;
use std::path::Path;

/// İşlem öncesi indeks ağacının OID'i. Boş indekste gerçek bir ağaç yazılamaz;
/// o durumda bilinen boş ağaç OID'i döner (4b825dc... = `git mktree` boşluğu).
fn snapshot_index_tree(repo: &Repository) -> Result<String> {
    let tree = match repo.index()?.write_tree() {
        Ok(oid) => oid,
        Err(_) => repo.treebuilder(None)?.write()?,
    };
    Ok(tree.to_string())
}

fn record_index(repo: &Repository, before: &str, summary: &str, kind: OpKind) {
    undo::record(
        repo,
        kind,
        summary,
        Some(UndoData::IndexTree {
            tree: before.into(),
        }),
    );
}

// ---------------------------------------------------------------------------
// Dosya bazlı
// ---------------------------------------------------------------------------

/// Yolları indekse ekle. Silinmiş dosyalar indeksten düşürülür; takipsiz
/// (untracked) dosyalar eklenir. Yeniden adlandırmalar iki uçta da işlenir.
pub fn stage_paths(repo: &Repository, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let before = snapshot_index_tree(repo)?;
    let mut index = repo.index()?;
    // Durumu tek taramada al: dosya başına status_file çağırmak binlerce
    // dosyada dakikalar sürer.
    let mut opts = git2::StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false);
    let statuses = repo.statuses(Some(&mut opts))?;
    let mut deleted = std::collections::HashSet::new();
    let mut known = std::collections::HashSet::new();
    for e in statuses.iter() {
        if let Some(p) = e.path() {
            known.insert(p.to_string());
            if e.status().is_wt_deleted() {
                deleted.insert(p.to_string());
            }
        }
    }
    for p in paths {
        let path = Path::new(p);
        if deleted.contains(p) {
            index.remove_path(path)?;
        } else if known.contains(p) || repo.workdir().map(|w| w.join(p).is_file()).unwrap_or(false)
        {
            index.add_path(path)?;
        } else {
            return Err(BranchError::msg(format!("dosya bulunamadı: {p}")));
        }
    }
    index.write()?;
    record_index(
        repo,
        &before,
        &format!("{} dosya aşamalandı", paths.len()),
        OpKind::Stage,
    );
    Ok(())
}

/// Seçili dosyaları HEAD sürümüne döndür (unstage). Boş depoda HEAD yoktur;
/// hedef olarak `None` geçilir ve libgit2 dosyaları indeksten tamamen düşürür —
/// bu davranış `git rm --cached` değil, unborn HEAD'de beklenen `git reset`'tir.
pub fn unstage_paths(repo: &Repository, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let before = snapshot_index_tree(repo)?;
    let head = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    let target = head.as_ref().map(|c| c.as_object());
    repo.reset_default(target, paths)?;
    record_index(
        repo,
        &before,
        &format!("{} dosya unstaged", paths.len()),
        OpKind::Unstage,
    );
    Ok(())
}

/// Tüm değişiklikleri stage'le (değişen + silinen + takipsiz; yok sayılanlar hariç).
/// Yeniden adlandırmanın eski yolu da silinmek üzere listeye eklenir.
pub fn stage_all(repo: &Repository) -> Result<()> {
    let st = crate::status::status(repo)?;
    let mut paths: Vec<String> = Vec::new();
    for e in &st.entries {
        if e.workdir || e.kind == crate::diff::ChangeKind::New {
            paths.push(e.path.clone());
            if let Some(old) = &e.old_path {
                paths.push(old.clone());
            }
        }
    }
    paths.sort();
    paths.dedup();
    stage_paths(repo, &paths)
}

/// Tüm stage'lenmiş değişiklikleri geri al.
pub fn unstage_all(repo: &Repository) -> Result<()> {
    let st = crate::status::status(repo)?;
    let paths: Vec<String> = st
        .entries
        .iter()
        .filter(|e| e.staged)
        .map(|e| e.path.clone())
        .collect();
    unstage_paths(repo, &paths)
}

// ---------------------------------------------------------------------------
// Hunk / satır bazlı
// ---------------------------------------------------------------------------

/// Unstaged tarafından hunk'ları indekse ekle.
pub fn stage_hunks(repo: &Repository, file: &FileDiff, hunks: &[usize]) -> Result<()> {
    let before = snapshot_index_tree(repo)?;
    let patch = diff::patch_for_hunks(file, hunks, false)?;
    diff::apply_patch_to_index(repo, &patch)?;
    record_index(
        repo,
        &before,
        &format!("{} hunk stage'lendi: {}", hunks.len(), file.path()),
        OpKind::Stage,
    );
    Ok(())
}

/// Unstaged tarafından seçili satırları indekse ekle.
pub fn stage_lines(repo: &Repository, file: &FileDiff, selection: &[(usize, usize)]) -> Result<()> {
    let before = snapshot_index_tree(repo)?;
    let patch = diff::patch_for_lines(file, selection, false)?;
    diff::apply_patch_to_index(repo, &patch)?;
    record_index(
        repo,
        &before,
        &format!("{} satır stage'lendi: {}", selection.len(), file.path()),
        OpKind::Stage,
    );
    Ok(())
}

/// Stage'lenmiş hunk'ları geri al (HEAD→index diff'i ters uygulanır).
/// `file` STAGED tarafın diff'i olmalıdır.
pub fn unstage_hunks(repo: &Repository, file: &FileDiff, hunks: &[usize]) -> Result<()> {
    let before = snapshot_index_tree(repo)?;
    let patch = diff::patch_for_hunks(file, hunks, true)?;
    diff::apply_patch_to_index(repo, &patch)?;
    record_index(
        repo,
        &before,
        &format!("{} hunk unstaged: {}", hunks.len(), file.path()),
        OpKind::Unstage,
    );
    Ok(())
}

/// Stage'lenmiş satırları geri al.
pub fn unstage_lines(
    repo: &Repository,
    file: &FileDiff,
    selection: &[(usize, usize)],
) -> Result<()> {
    let before = snapshot_index_tree(repo)?;
    let patch = diff::patch_for_lines(file, selection, true)?;
    diff::apply_patch_to_index(repo, &patch)?;
    record_index(
        repo,
        &before,
        &format!("{} satır unstaged: {}", selection.len(), file.path()),
        OpKind::Unstage,
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Discard (geri alınamaz değil: WorkdirPatch kaydıyla geri alınabilir)
// ---------------------------------------------------------------------------

/// Unstaged hunk'ları çalışma dizininden at. `file` UNSTAGED tarafın diff'i.
pub fn discard_hunks(repo: &Repository, file: &FileDiff, hunks: &[usize]) -> Result<()> {
    let patch = diff::patch_for_whole_file(file);
    let reverse = diff::patch_for_hunks(file, hunks, true)?;
    diff::apply_patch_to_workdir(repo, &reverse)?;
    undo::record(
        repo,
        OpKind::Discard,
        format!("{} hunk atıldı: {}", hunks.len(), file.path()),
        Some(UndoData::WorkdirPatch {
            patch: String::from_utf8_lossy(&patch).into_owned(),
        }),
    );
    Ok(())
}

/// Unstaged satır seçimini çalışma dizininden at.
pub fn discard_lines(
    repo: &Repository,
    file: &FileDiff,
    selection: &[(usize, usize)],
) -> Result<()> {
    let patch = diff::patch_for_whole_file(file);
    let reverse = diff::patch_for_lines(file, selection, true)?;
    diff::apply_patch_to_workdir(repo, &reverse)?;
    undo::record(
        repo,
        OpKind::Discard,
        format!("{} satır atıldı: {}", selection.len(), file.path()),
        Some(UndoData::WorkdirPatch {
            patch: String::from_utf8_lossy(&patch).into_owned(),
        }),
    );
    Ok(())
}

/// Dosyaların unstaged değişikliklerini kalıcı olarak at (indeks sürümüne dön).
/// Takipsiz dosyalar silinir. Önce patch kaydı yazılır: geri alım dosyayı yeniden
/// oluşturur ya da değişiklikleri yeniden uygular.
pub fn discard_workdir_paths(repo: &Repository, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut patches = Vec::new();
    let mut tracked = Vec::new();
    let mut untracked = Vec::new();
    // Tek diff: dosya başına diff üretmek binlerce dosyada çok yavaş.
    let files = diff::diff_paths(repo, DiffSide::Unstaged, paths)?;
    let mut seen = std::collections::HashSet::new();
    for f in &files {
        patches.push(diff::patch_for_whole_file(f));
        seen.insert(f.new_path.clone());
        // Takipsiz dosyanın unstaged diff'i "New" türündedir.
        if f.kind == crate::diff::ChangeKind::New {
            untracked.push(f.new_path.clone());
        } else {
            tracked.push(f.new_path.clone());
        }
    }
    for p in paths {
        if !seen.contains(p)
            && !files
                .iter()
                .any(|f| f.new_path.starts_with(&format!("{p}/")))
        {
            untracked.push(p.clone()); // boş içerikli yeni dosya vb.
        }
    }

    let joined = patches.concat();
    if !tracked.is_empty() {
        // checkout_index, indeks sürümünü çalışma dizinine yazar (force ile üzerine).
        let mut index = repo.index()?;
        let mut opts = CheckoutBuilder::new();
        opts.force();
        for p in &tracked {
            opts.path(p);
        }
        repo.checkout_index(Some(&mut index), Some(&mut opts))?;
    }
    for p in &untracked {
        let full = repo
            .workdir()
            .ok_or_else(|| BranchError::msg("bare depo"))?
            .join(p);
        if full.is_file() {
            std::fs::remove_file(&full).map_err(BranchError::Io)?;
        } else if full.is_dir() {
            std::fs::remove_dir_all(&full).map_err(BranchError::Io)?;
        }
    }

    undo::record(
        repo,
        OpKind::Discard,
        format!("{} dosyanın değişiklikleri atıldı", paths.len()),
        Some(UndoData::WorkdirPatch {
            patch: String::from_utf8_lossy(&joined).into_owned(),
        }),
    );
    Ok(())
}

/// Stage'lenmiş değişiklikleri de dahil ederek dosyaları HEAD sürümüne döndür.
/// (GitHub Desktop'taki "Discard all changes".)
pub fn discard_all(repo: &Repository) -> Result<()> {
    let st = crate::status::status(repo)?;
    let mut paths: Vec<String> = st.entries.iter().map(|e| e.path.clone()).collect();
    paths.sort();
    paths.dedup();

    // Bütün diff'i (HEAD→workdir) patch olarak sakla; geri alım yeniden uygular.
    let files = diff::diff_all(repo, DiffSide::Staged, true)?;
    let files2 = diff::diff_all(repo, DiffSide::Unstaged, true)?;
    let mut patch = Vec::new();
    for f in files.iter().chain(files2.iter()) {
        patch.extend_from_slice(&diff::patch_for_whole_file(f));
    }

    let head = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    if let Some(c) = &head {
        let tree = c.tree()?;
        let mut opts = CheckoutBuilder::new();
        opts.force();
        repo.checkout_tree(tree.as_object(), Some(&mut opts))?;
        // İndeksi de HEAD ağacına çek.
        let mut index = repo.index()?;
        index.read_tree(&tree)?;
        index.write()?;
    }
    // Takipsiz dosyaları sil (HEAD'de yoklar zaten).
    for p in &paths {
        let is_tracked = repo
            .status_file(Path::new(p))
            .map(|s| !s.is_wt_new())
            .unwrap_or(false);
        if !is_tracked {
            let full = repo.workdir().unwrap().join(p);
            if full.is_file() {
                let _ = std::fs::remove_file(&full);
            } else if full.is_dir() {
                let _ = std::fs::remove_dir_all(&full);
            }
        }
    }

    undo::record(
        repo,
        OpKind::Discard,
        "tüm değişiklikler atıldı",
        Some(UndoData::WorkdirPatch {
            patch: String::from_utf8_lossy(&patch).into_owned(),
        }),
    );
    Ok(())
}

#[cfg(test)]
mod bulk_tests {
    use super::*;

    /// Klasör düzeyi işlemler binlerce dosyada da hızlı ve doğru olmalı.
    #[test]
    fn bulk_stage_and_discard_folder() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "T").unwrap();
        cfg.set_str("user.email", "t@e.st").unwrap();
        std::fs::write(dir.path().join("a.txt"), "1\n").unwrap();
        let mut ix = repo.index().unwrap();
        ix.add_path(Path::new("a.txt")).unwrap();
        ix.write().unwrap();
        crate::commit::commit(&repo, &crate::AppConfig::default(), "c").unwrap();

        std::fs::create_dir_all(dir.path().join("gen")).unwrap();
        let n = 3000;
        let paths: Vec<String> = (0..n)
            .map(|i| {
                let p = format!("gen/f{i}.txt");
                std::fs::write(dir.path().join(&p), format!("{i}\n")).unwrap();
                p
            })
            .collect();
        std::fs::write(dir.path().join("a.txt"), "2\n").unwrap();

        let t = std::time::Instant::now();
        stage_paths(&repo, &paths).unwrap();
        assert!(
            t.elapsed().as_secs() < 20,
            "toplu aşamalama yavaş: {:?}",
            t.elapsed()
        );
        let st = crate::status::status(&repo).unwrap();
        assert_eq!(st.entries.iter().filter(|e| e.staged).count(), n);

        unstage_paths(&repo, &paths).unwrap();
        let t = std::time::Instant::now();
        let mut targets = paths.clone();
        targets.push("a.txt".into());
        discard_workdir_paths(&repo, &targets).unwrap();
        assert!(
            t.elapsed().as_secs() < 20,
            "toplu geri atma yavaş: {:?}",
            t.elapsed()
        );
        assert!(crate::status::status(&repo).unwrap().entries.is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "1\n"
        );
    }
}
