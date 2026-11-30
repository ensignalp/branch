//! Dal ve etiket yönetimi: listele, oluştur, değiştir, sil, yeniden adlandır,
//! upstream bağla. Yıkıcı işlemler (silme) geri-alma kaydıyla günlüğe girer;
//! UI'da ayrıca onay diyaloğu zorunludur.

use crate::error::{BranchError, Result};
use crate::undo::{self, OpKind, UndoData};
use git2::{BranchType, Oid, Repository};

#[derive(Debug, Clone)]
pub struct BranchInfo {
    pub name: String,
    pub is_head: bool,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub short: String,
    pub subject: String,
    pub time: i64,
}

#[derive(Debug, Clone)]
pub struct TagInfo {
    pub name: String,
    pub short: String,
    pub subject: String,
    pub time: i64,
}

#[derive(Debug, Clone, Default)]
pub struct BranchList {
    pub local: Vec<BranchInfo>,
    /// "origin/main" biçiminde, "origin" öneki korunur.
    pub remote: Vec<BranchInfo>,
    pub tags: Vec<TagInfo>,
}

fn commit_meta(repo: &Repository, oid: Option<Oid>) -> (String, String, i64) {
    match oid.and_then(|o| repo.find_commit(o).ok()) {
        Some(c) => {
            let short = c.id().to_string()[..7].to_string();
            let subject = c.summary().unwrap_or("").to_string();
            (short, subject, c.time().seconds())
        }
        None => ("-".into(), String::new(), 0),
    }
}

/// Tüm dallar (yerel + uzak) ve etiketler.
pub fn list(repo: &Repository) -> Result<BranchList> {
    let head_name = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()));

    let mut out = BranchList::default();

    for kind in [BranchType::Local, BranchType::Remote] {
        let branches = repo.branches(Some(kind))?;
        for b in branches {
            let (branch, _) = b?;
            let name = branch.name()?.unwrap_or("").to_string();
            if name.ends_with("/HEAD") {
                continue; // origin/HEAD simgesi listede gürültü olur.
            }
            let oid = branch.get().target();
            let (short, subject, time) = commit_meta(repo, oid);

            let (upstream, ahead, behind) = if kind == BranchType::Local {
                match branch.upstream() {
                    Ok(up) => {
                        let up_oid = up.get().target();
                        let ab = oid
                            .zip(up_oid)
                            .and_then(|(l, u)| repo.graph_ahead_behind(l, u).ok())
                            .unwrap_or((0, 0));
                        (up.name()?.map(|n| n.to_string()), ab.0, ab.1)
                    }
                    Err(_) => (None, 0, 0),
                }
            } else {
                (None, 0, 0)
            };

            let info = BranchInfo {
                is_head: kind == BranchType::Local && head_name.as_deref() == Some(name.as_str()),
                name,
                upstream,
                ahead,
                behind,
                short,
                subject,
                time,
            };
            if kind == BranchType::Local {
                out.local.push(info);
            } else {
                out.remote.push(info);
            }
        }
    }

    let mut tag_list: Vec<(Oid, Vec<u8>)> = Vec::new();
    repo.tag_foreach(|oid, name| {
        tag_list.push((oid, name.to_vec()));
        true
    })?;
    for (oid, name) in tag_list {
        let name = String::from_utf8_lossy(&name["refs/tags/".len()..]).into_owned();
        let obj = repo.find_object(oid, None)?;
        // Ek açıklamalı etiket hedef commit'e iner.
        let commit = obj.peel_to_commit().ok();
        let (short, subject, time) = commit_meta(repo, commit.map(|c| c.id()));
        out.tags.push(TagInfo {
            name,
            short,
            subject,
            time,
        });
    }
    out.tags.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(out)
}

/// Yerel dal oluştur. `from` boşsa HEAD'den. Boş depoda dal yalnızca
/// HEAD göstergesi olarak kurulur (ilk commit o dala yazılır).
pub fn create(repo: &Repository, name: &str, from: Option<&str>) -> Result<()> {
    if repo.find_branch(name, BranchType::Local).is_ok() {
        return Err(BranchError::msg(format!("'{name}' dalı zaten var")));
    }
    let target = match from {
        Some(f) if !f.is_empty() => repo.revparse_single(f)?.peel_to_commit()?,
        _ => repo.head().and_then(|h| h.peel_to_commit()).or_else(|_| {
            repo.revparse_single("HEAD")
                .and_then(|o| o.peel_to_commit())
        })?,
    };
    let oid = target.id();
    repo.branch(name, &target, false)?;
    undo::record(
        repo,
        OpKind::BranchCreate,
        format!("dal oluşturuldu: {name}"),
        Some(UndoData::RefRestore {
            reference: format!("refs/heads/{name}"),
            target: None,
        }),
    );
    let _ = oid;
    Ok(())
}

/// Dala geç. Boş depada henüz var olmayan dala geçiş HEAD'i o dala taşır.
pub fn checkout(repo: &Repository, name: &str) -> Result<()> {
    if repo.head().is_err() {
        // Unborn HEAD: dal varsa ona geç, yoksa HEAD'i yeni dala yönelt.
        if repo.find_branch(name, BranchType::Local).is_ok() {
            return crate::repo::checkout_ref(repo, &format!("refs/heads/{name}"));
        }
        repo.set_head(&format!("refs/heads/{name}"))?;
        return Ok(());
    }
    crate::repo::checkout_ref(repo, &format!("refs/heads/{name}"))
}

/// Uzak dala geç (`origin/x`): yerel `x` yoksa uzağı izleyen dal olarak
/// oluşturur, varsa ona geçer. Dönen değer geçilen yerel dal adıdır.
pub fn checkout_remote(repo: &Repository, remote_branch: &str) -> Result<String> {
    let (_, local) = remote_branch
        .split_once('/')
        .ok_or_else(|| BranchError::msg("uzak dal adı 'uzak/dal' biçiminde olmalı"))?;
    if repo.find_branch(local, BranchType::Local).is_err() {
        let commit = repo
            .find_branch(remote_branch, BranchType::Remote)?
            .get()
            .peel_to_commit()?;
        let mut b = repo.branch(local, &commit, false)?;
        b.set_upstream(Some(remote_branch))?;
        undo::record(
            repo,
            OpKind::BranchCreate,
            format!("dal oluşturuldu: {local} ← {remote_branch}"),
            Some(UndoData::RefRestore {
                reference: format!("refs/heads/{local}"),
                target: None,
            }),
        );
    }
    crate::repo::checkout_ref(repo, &format!("refs/heads/{local}"))?;
    Ok(local.to_string())
}

/// Yerel dalı sil (HEAD'dekiler reddedilir). `force` birleştirilmemiş
/// commit'leri de siler; UI onay diyaloğu ile kullanır.
pub fn delete_local(repo: &Repository, name: &str, force: bool) -> Result<()> {
    let head_name = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()));
    if head_name.as_deref() == Some(name) {
        return Err(BranchError::msg(format!(
            "'{name}' üzerinde bulunduğun dal silinemez"
        )));
    }
    let mut branch = repo.find_branch(name, BranchType::Local)?;
    let target = branch.get().target().map(|o| o.to_string());
    // Birleştirilmemiş dalı koru: dal ucu HEAD'den erişilebilir mi?
    if !force {
        let tip = branch.get().target();
        let head_oid = repo.head().ok().and_then(|h| h.target());
        if let (Some(tip), Some(head_oid)) = (tip, head_oid)
            && let Ok(base) = repo.merge_base(tip, head_oid)
            && base != tip
        {
            return Err(BranchError::msg(format!(
                "'{name}' dalında birleştirilmemiş commit'ler var — zorla silmeyi onaylayın"
            )));
        }
    }
    branch.delete()?;
    undo::record(
        repo,
        OpKind::BranchDelete,
        format!("dal silindi: {name}"),
        Some(UndoData::RefRestore {
            reference: format!("refs/heads/{name}"),
            target,
        }),
    );
    Ok(())
}

/// Yerel dalı yeniden adlandır.
pub fn rename(repo: &Repository, old: &str, new: &str) -> Result<()> {
    let mut branch = repo.find_branch(old, BranchType::Local)?;
    let target = branch.get().target().map(|o| o.to_string());
    branch.rename(new, false)?;
    undo::record(
        repo,
        OpKind::BranchCreate,
        format!("dal yeniden adlandırıldı: {old} → {new}"),
        Some(UndoData::RefRestore {
            reference: format!("refs/heads/{old}"),
            target,
        }),
    );
    Ok(())
}

/// Etiket oluştur. `message` verilirse ek açıklamalı (annotated) olur.
pub fn tag_create(
    repo: &Repository,
    name: &str,
    target: Option<&str>,
    message: Option<&str>,
) -> Result<()> {
    let obj = match target {
        Some(t) if !t.is_empty() => repo.revparse_single(t)?,
        _ => repo.head()?.peel_to_commit()?.as_object().clone(),
    };
    match message {
        Some(m) if !m.trim().is_empty() => {
            let sig = repo.signature().map_err(|_| {
                BranchError::msg("etiket imzası için user.name/email gerekli — Ayarlar → Git")
            })?;
            repo.tag(name, &obj, &sig, m, false)?;
        }
        _ => {
            repo.tag_lightweight(name, &obj, false)?;
        }
    }
    undo::record(
        repo,
        OpKind::TagCreate,
        format!("etiket oluşturuldu: {name}"),
        Some(UndoData::RefRestore {
            reference: format!("refs/tags/{name}"),
            target: None,
        }),
    );
    Ok(())
}

/// Etiketi sil (geri alım kaydıyla).
pub fn tag_delete(repo: &Repository, name: &str) -> Result<()> {
    let mut reference = repo.find_reference(&format!("refs/tags/{name}"))?;
    let target = reference.target().map(|o| o.to_string());
    reference.delete()?;
    undo::record(
        repo,
        OpKind::TagDelete,
        format!("etiket silindi: {name}"),
        Some(UndoData::RefRestore {
            reference: format!("refs/tags/{name}"),
            target,
        }),
    );
    Ok(())
}

/// Yerel dalı uzak karşılığına bağla (`git branch -u origin/x`).
pub fn set_upstream(repo: &Repository, branch: &str, upstream: &str) -> Result<()> {
    let mut b = repo.find_branch(branch, BranchType::Local)?;
    b.set_upstream(Some(upstream))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_with_commit() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "T").unwrap();
        cfg.set_str("user.email", "t@e.st").unwrap();
        std::fs::write(dir.path().join("f"), "x\n").unwrap();
        let mut ix = repo.index().unwrap();
        ix.add_path(std::path::Path::new("f")).unwrap();
        ix.write().unwrap();
        {
            let tree_oid = ix.write_tree().unwrap();
            let tree = repo.find_tree(tree_oid).unwrap();
            let sig = repo.signature().unwrap();
            repo.commit(Some("HEAD"), &sig, &sig, "c0", &tree, &[])
                .unwrap();
        }
        (dir, repo)
    }

    #[test]
    fn create_checkout_delete_cycle() {
        let (_dir, repo) = repo_with_commit();
        create(&repo, "feature", None).unwrap();
        checkout(&repo, "feature").unwrap();
        assert_eq!(repo.head().unwrap().shorthand().unwrap(), "feature");

        checkout(&repo, "master").unwrap();
        delete_local(&repo, "feature", false).unwrap();
        assert!(repo.find_branch("feature", BranchType::Local).is_err());

        // HEAD'deki dal silinemez.
        assert!(delete_local(&repo, "master", false).is_err());
    }

    #[test]
    fn tags_roundtrip() {
        let (_dir, repo) = repo_with_commit();
        tag_create(&repo, "v1", None, Some("ilk sürüm")).unwrap();
        tag_create(&repo, "light", None, None).unwrap();
        let l = list(&repo).unwrap();
        assert_eq!(l.tags.len(), 2);
        tag_delete(&repo, "v1").unwrap();
        assert_eq!(list(&repo).unwrap().tags.len(), 1);
    }

    #[test]
    fn rename_keeps_undo_target() {
        let (_dir, repo) = repo_with_commit();
        rename(&repo, "master", "main").unwrap();
        assert!(repo.find_branch("main", BranchType::Local).is_ok());
        assert!(repo.find_branch("master", BranchType::Local).is_err());
    }
}
