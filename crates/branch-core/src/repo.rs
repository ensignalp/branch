//! Depo açma, oluşturma, klonlama, özet ve ortak yardımcılar.

use crate::config::AppConfig;
use crate::error::{BranchError, Result};
use git2::build::CheckoutBuilder;
use git2::{Repository, Signature};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct RepoSummary {
    pub name: String,
    pub path: String,
    pub head_branch: Option<String>,
    pub head_short: Option<String>,
    pub remote_name: Option<String>,
    pub remote_url: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub is_empty: bool,
    /// "clean" | "merge" | "revert" | "cherry_pick" | ...
    pub state: String,
}

#[derive(Debug, Clone, Copy)]
pub struct CloneProgress {
    pub objects: usize,
    pub total_objects: usize,
    pub bytes: usize,
}

pub fn open(path: &str) -> Result<Repository> {
    let p = Path::new(path);
    Repository::open(p)
        .or_else(|_| Repository::discover(p))
        .map_err(|e| BranchError::NotRepository(format!("{path}: {e}")))
}

pub fn init(path: &str, default_branch: &str) -> Result<Repository> {
    let p = Path::new(path);
    std::fs::create_dir_all(p).map_err(BranchError::Io)?;
    let repo = Repository::init(p)?;
    // Boş depoda dal adını belirle (ilk commit bu ref'e yazılır).
    repo.set_head(&format!("refs/heads/{default_branch}"))?;
    Ok(repo)
}

pub fn clone(url: &str, dest: &str, progress: &dyn Fn(CloneProgress)) -> Result<Repository> {
    clone_with(url, dest, progress, None)
}

/// İptal destekli klonlama; iptal ya da hatada yarım inen dizin silinir.
pub fn clone_with(
    url: &str,
    dest: &str,
    progress: &dyn Fn(CloneProgress),
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Repository> {
    let mut callbacks = git2::RemoteCallbacks::new();
    callbacks.credentials(crate::sync::credentials_with_limit());
    callbacks.transfer_progress(|stats| {
        progress(CloneProgress {
            objects: stats.received_objects(),
            total_objects: stats.total_objects(),
            bytes: stats.received_bytes(),
        });
        !cancel
            .map(|c| c.load(std::sync::atomic::Ordering::Relaxed))
            .unwrap_or(false)
    });
    let mut fo = git2::FetchOptions::new();
    fo.remote_callbacks(callbacks);
    let mut builder = git2::build::RepoBuilder::new();
    builder.fetch_options(fo);
    builder.clone(url, Path::new(dest)).map_err(|e| {
        // Kısmen inen dizini temizle ki kullanıcı aynı yola tekrar deneyebilsin.
        let _ = std::fs::remove_dir_all(dest);
        if e.code() == git2::ErrorCode::Auth {
            BranchError::Auth(format!("klonlama için kimlik gerekli: {}", e.message()))
        } else {
            crate::sync::cancelled_or(e, cancel)
        }
    })
}

/// Uzak depoyu kur ya da varsa URL'sini güncelle (publish akışı).
pub fn set_remote(repo: &Repository, name: &str, url: &str) -> Result<()> {
    if repo.find_remote(name).is_ok() {
        repo.remote_set_url(name, url)?;
    } else {
        repo.remote(name, url)?;
    }
    Ok(())
}

/// Unborn HEAD'de dal adını .git/HEAD dosyasından okur ("ref: refs/heads/x").
fn unborn_branch(repo: &Repository) -> Option<String> {
    let text = std::fs::read_to_string(repo.path().join("HEAD")).ok()?;
    let line = text.lines().next()?;
    line.strip_prefix("ref: refs/heads/").map(|s| s.to_string())
}

pub fn summary(repo: &Repository) -> Result<RepoSummary> {
    let path = repo
        .workdir()
        .or_else(|| repo.path().parent())
        .unwrap_or_else(|| Path::new("."))
        .to_string_lossy()
        .trim_end_matches('/')
        .to_string();
    let name = Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.clone());

    let head = repo.head().ok();
    let head_branch = head
        .as_ref()
        .map(|h| h.shorthand().unwrap_or("HEAD").to_string())
        .or_else(|| unborn_branch(repo));
    let head_short = head
        .as_ref()
        .and_then(|h| h.target())
        .map(|oid| oid.to_string()[..7].to_string());

    let (ahead, behind) = ahead_behind(repo).unwrap_or((0, 0));

    let remote_name = repo
        .remotes()?
        .iter()
        .flatten()
        .find(|n| *n == "origin")
        .map(|n| n.to_string())
        .or_else(|| {
            repo.remotes()
                .ok()
                .and_then(|r| r.iter().flatten().next().map(|n| n.to_string()))
        });
    let remote_url = remote_name
        .as_ref()
        .and_then(|n| repo.find_remote(n).ok())
        .and_then(|r| r.url().map(|u| u.to_string()));

    Ok(RepoSummary {
        name,
        path,
        head_branch,
        head_short,
        remote_name,
        remote_url,
        ahead,
        behind,
        is_empty: head.is_none(),
        state: state_name(repo),
    })
}

pub fn state_name(repo: &Repository) -> String {
    match repo.state() {
        git2::RepositoryState::Clean => "clean".into(),
        git2::RepositoryState::Merge => "merge".into(),
        git2::RepositoryState::Revert | git2::RepositoryState::RevertSequence => "revert".into(),
        git2::RepositoryState::CherryPick | git2::RepositoryState::CherryPickSequence => {
            "cherry_pick".into()
        }
        git2::RepositoryState::Rebase
        | git2::RepositoryState::RebaseInteractive
        | git2::RepositoryState::RebaseMerge => "rebase".into(),
        _ => "other".into(),
    }
}

/// Geçerli dal ile upstream'i arasındaki ileri/geri sayısı.
pub fn ahead_behind(repo: &Repository) -> Result<(usize, usize)> {
    let head = repo.head()?;
    let local_oid = head
        .target()
        .ok_or_else(|| BranchError::msg("HEAD çözümlenemedi"))?;
    let branch_name = head
        .shorthand()
        .ok_or_else(|| BranchError::msg("detached HEAD"))?;
    let branch = repo.find_branch(branch_name, git2::BranchType::Local)?;
    let upstream = branch
        .upstream()
        .map_err(|_| BranchError::msg("upstream yok"))?;
    let up_oid = upstream
        .get()
        .target()
        .ok_or_else(|| BranchError::msg("upstream çözümlenemedi"))?;
    let (ahead, behind) = repo.graph_ahead_behind(local_oid, up_oid)?;
    Ok((ahead, behind))
}

/// Commit imzası: önce deponun kendi yapılandırması, yoksa uygulama ayarları.
pub fn signature(repo: &Repository, cfg: &AppConfig) -> Result<Signature<'static>> {
    if let Ok(sig) = repo.signature() {
        return Ok(sig);
    }
    let name = cfg
        .git
        .user_name
        .clone()
        .ok_or_else(|| BranchError::msg("user.name yok — Ayarlar → Git bölümünü doldurun"))?;
    let email = cfg
        .git
        .user_email
        .clone()
        .ok_or_else(|| BranchError::msg("user.email yok — Ayarlar → Git bölümünü doldurun"))?;
    Signature::now(&name, &email).map_err(BranchError::Git)
}

/// Düşük seviye dal değiştirme (branches.rs ve undo.rs ortak kullanır).
/// Kirli çalışma dizininde çakışan dosyalar varsa libgit2 hata verir;
/// UI bunu "önce stash'leyin" önerisine çevirir.
pub fn checkout_ref(repo: &Repository, refname: &str) -> Result<()> {
    let obj = repo.revparse_single(refname)?;
    // Boş depada ağaç yoktur; yalnızca HEAD'i taşı.
    if let Ok(commit) = obj.clone().peel_to_commit() {
        let tree = commit.tree()?;
        repo.checkout_tree(tree.as_object(), Some(&mut CheckoutBuilder::new().safe()))?;
    }
    repo.set_head(refname)?;
    Ok(())
}

/// Zorla dal değiştirme: çalışma dizinini hedef ağaçla eşitler.
/// Yalnız çağıran taraf tüm çalışma dizini durumunu yamalarla saklamışsa
/// kullanılmalı (lanes.rs geri yükleme akışı).
pub fn checkout_ref_force(repo: &Repository, refname: &str) -> Result<()> {
    let obj = repo.revparse_single(refname)?;
    if let Ok(commit) = obj.clone().peel_to_commit() {
        let tree = commit.tree()?;
        repo.checkout_tree(tree.as_object(), Some(&mut CheckoutBuilder::new().force()))?;
    }
    repo.set_head(refname)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_and_summary() {
        let dir = tempfile::tempdir().unwrap();
        let repo = init(dir.path().to_str().unwrap(), "main").unwrap();
        let s = summary(&repo).unwrap();
        assert!(s.is_empty);
        assert_eq!(s.head_branch.as_deref(), Some("main"));
        assert_eq!(s.state, "clean");
    }

    #[test]
    fn open_rejects_plain_dir() {
        let dir = tempfile::tempdir().unwrap();
        let err = open(dir.path().to_str().unwrap());
        assert!(matches!(err, Err(BranchError::NotRepository(_))));
    }
}
