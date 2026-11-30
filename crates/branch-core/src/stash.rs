//! Stash: kaydet, listele, uygula, pop, düşür.
//!
//! Uygulama çakışma üretirse hata `Conflict` türüne map'lenir; çalışma dizini
//! libgit2 tarafından çakışma işaretleriyle bırakılır ve merge.rs'teki çözüm
//! araçları kullanılabilir.

use crate::config::AppConfig;
use crate::error::{BranchError, Result};
use git2::{Repository, StashApplyOptions, StashFlags};

#[derive(Debug, Clone)]
pub struct StashInfo {
    /// 0 tabanlı sıra.
    pub index: usize,
    pub message: String,
    pub oid: String,
}

/// Çalışma dizinini (ve isteğe bağlı takipsiz dosyaları) stash'ler.
/// Stash'lenecek değişiklik yoksa hata verir.
pub fn save(
    repo: &mut Repository,
    cfg: &AppConfig,
    message: Option<&str>,
    include_untracked: bool,
) -> Result<String> {
    let st = crate::status::status(repo)?;
    if st.entries.is_empty() {
        return Err(BranchError::msg("stash'lenecek değişiklik yok"));
    }
    let sig = crate::repo::signature(repo, cfg)?;
    let mut flags = StashFlags::empty();
    if include_untracked {
        flags.insert(StashFlags::INCLUDE_UNTRACKED);
    }
    let oid = repo.stash_save2(&sig, message, Some(flags))?;
    Ok(oid.to_string())
}

pub fn list(repo: &mut Repository) -> Result<Vec<StashInfo>> {
    let mut out = Vec::new();
    repo.stash_foreach(|index, message, oid| {
        out.push(StashInfo {
            index,
            // libgit2 mesajı "On <dal>: <metin>" biçiminde yazar.
            message: message.to_string(),
            oid: oid.to_string(),
        });
        true
    })?;
    Ok(out)
}

fn apply_opts(reinstate_index: bool) -> Option<StashApplyOptions<'static>> {
    if reinstate_index {
        let mut opts = StashApplyOptions::new();
        opts.reinstantiate_index();
        Some(opts)
    } else {
        None
    }
}

/// Stash çakışması hata kodunu, yol listesi okuyarak Conflict'e çevirir.
fn map_conflict(repo: &Repository, e: git2::Error) -> BranchError {
    if e.code() == git2::ErrorCode::MergeConflict {
        BranchError::Conflict {
            paths: crate::merge::conflict_paths(repo).unwrap_or_default(),
        }
    } else {
        BranchError::Git(e)
    }
}

/// Stash'i uygula (listede kalır). Çakışmada Conflict hatası döner.
/// Stash içeriği (önizleme): stash commit'inin ilk ebeveynine göre farkı,
/// varsa takipsiz dosyalar (üçüncü ebeveyn) dahil.
pub fn files(repo: &mut Repository, index: usize) -> Result<Vec<crate::diff::FileDiff>> {
    let mut oids = Vec::new();
    repo.stash_foreach(|_, _, oid| {
        oids.push(*oid);
        true
    })?;
    let oid = *oids
        .get(index)
        .ok_or_else(|| BranchError::msg(format!("stash@{{{index}}} bulunamadı")))?;
    let c = repo.find_commit(oid)?;
    let base = c.parent(0)?.tree()?;
    let diff = repo.diff_tree_to_tree(Some(&base), Some(&c.tree()?), None)?;
    let mut out = crate::diff::collect_diff(&diff)?;
    if c.parent_count() >= 3 {
        let untracked = c.parent(2)?.tree()?;
        let d2 = repo.diff_tree_to_tree(None, Some(&untracked), None)?;
        out.extend(crate::diff::collect_diff(&d2)?);
    }
    Ok(out)
}

pub fn apply(repo: &mut Repository, index: usize, reinstate_index: bool) -> Result<()> {
    let mut opts = apply_opts(reinstate_index);
    repo.stash_apply(index, opts.as_mut())
        .map_err(|e| map_conflict(repo, e))
}

/// Uygula ve başarılıysa listeden düşür.
pub fn pop(repo: &mut Repository, index: usize, reinstate_index: bool) -> Result<()> {
    let mut opts = apply_opts(reinstate_index);
    repo.stash_pop(index, opts.as_mut())
        .map_err(|e| map_conflict(repo, e))
}

/// Listedeki stash'i düşür (geri alınamaz — UI onay ister).
pub fn drop(repo: &mut Repository, index: usize) -> Result<()> {
    repo.stash_drop(index)?;
    Ok(())
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn stash_files_include_untracked() {
        let dir = tempfile::tempdir().unwrap();
        let mut repo = Repository::init(dir.path()).unwrap();
        let mut c = repo.config().unwrap();
        c.set_str("user.name", "T").unwrap();
        c.set_str("user.email", "t@e.st").unwrap();
        std::fs::write(dir.path().join("a.txt"), "1\n").unwrap();
        let mut ix = repo.index().unwrap();
        ix.add_path(std::path::Path::new("a.txt")).unwrap();
        ix.write().unwrap();
        crate::commit::commit(&repo, &AppConfig::default(), "c").unwrap();
        std::fs::write(dir.path().join("a.txt"), "2\n").unwrap();
        std::fs::write(dir.path().join("yeni.txt"), "y\n").unwrap();
        save(&mut repo, &AppConfig::default(), Some("deneme"), true).unwrap();
        let f = files(&mut repo, 0).unwrap();
        let names: Vec<&str> = f.iter().map(|f| f.new_path.as_str()).collect();
        assert!(
            names.contains(&"a.txt") && names.contains(&"yeni.txt"),
            "{names:?}"
        );
        assert!(files(&mut repo, 5).is_err());
    }
}
