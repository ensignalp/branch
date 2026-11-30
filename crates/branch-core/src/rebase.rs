//! Etkileşimsiz rebase: mevcut dalı başka bir ucun üzerine yeniden uygular.
//!
//! Akış: `start` adımları sırayla uygular. Çakışmada `Conflict` döner ve
//! rebase diskte (.git/rebase-merge) sürer; kullanıcı çakışma aracıyla
//! çözer, `continue_rebase` kalan adımlara devam eder, `abort_rebase` her şeyi
//! başlangıca döndürür. Bitince eski uç işlem geçmişine yazılır (geri alınabilir).

use crate::config::AppConfig;
use crate::error::{BranchError, Result};
use crate::undo::{self, OpKind, UndoData};
use git2::{Rebase, Repository};

#[derive(Debug, Clone, PartialEq)]
pub enum RebaseOutcome {
    /// Yeniden uygulanacak commit yoktu (zaten güncel).
    UpToDate,
    /// Tamamlandı; uygulanan commit sayısı.
    Done(usize),
}

fn ensure_clean_worktree(repo: &Repository) -> Result<()> {
    let mut opts = git2::StatusOptions::new();
    opts.include_untracked(false).include_ignored(false);
    if !repo.statuses(Some(&mut opts))?.is_empty() {
        return Err(BranchError::msg(
            "rebase için çalışma dizini temiz olmalı — değişiklikleri commit'leyin ya da stash'e alın",
        ));
    }
    Ok(())
}

/// Mevcut dalı `onto` (dal adı, "origin/main" ya da SHA) üzerine taşı.
pub fn start(repo: &Repository, cfg: &AppConfig, onto: &str) -> Result<RebaseOutcome> {
    if repo.state() != git2::RepositoryState::Clean {
        return Err(BranchError::msg(
            "sürmekte olan başka bir işlem var — önce tamamlayın ya da iptal edin",
        ));
    }
    ensure_clean_worktree(repo)?;
    let head = repo.head()?;
    if !head.is_branch() {
        return Err(BranchError::msg(
            "ayrık HEAD rebase edilemez — önce bir dala geçin",
        ));
    }
    let branch = repo.reference_to_annotated_commit(&head)?;
    let upstream =
        repo.find_annotated_commit(repo.revparse_single(onto)?.peel_to_commit()?.id())?;
    let (ahead, _behind) = repo.graph_ahead_behind(branch.id(), upstream.id())?;
    if repo.graph_descendant_of(branch.id(), upstream.id())? || branch.id() == upstream.id() {
        return Ok(RebaseOutcome::UpToDate);
    }
    let _ = ahead;
    let mut rebase = repo.rebase(Some(&branch), Some(&upstream), None, None)?;
    run(repo, cfg, &mut rebase)
}

/// Çakışmalar çözüldükten (ve çözümler indekse yazıldıktan) sonra devam et.
pub fn continue_rebase(repo: &Repository, cfg: &AppConfig) -> Result<RebaseOutcome> {
    let mut rebase = repo.open_rebase(None)?;
    if !crate::merge::conflict_paths(repo)?.is_empty() {
        return Err(BranchError::msg("çözülmemiş çakışmalar var"));
    }
    let sig = crate::repo::signature(repo, cfg)?;
    // Mevcut adımı (çözülmüş hâliyle) commit'le; zaten uygulanmışsa atla.
    if rebase.operation_current().is_some() {
        match rebase.commit(None, &sig, None) {
            Ok(_) => {}
            Err(e) if e.code() == git2::ErrorCode::Applied => {}
            Err(e) => return Err(e.into()),
        }
    }
    run(repo, cfg, &mut rebase)
}

pub fn abort_rebase(repo: &Repository) -> Result<()> {
    repo.open_rebase(None)?.abort()?;
    Ok(())
}

fn orig_head(repo: &Repository) -> Option<String> {
    [
        "rebase-merge/orig-head",
        "rebase-apply/orig-head",
        "ORIG_HEAD",
    ]
    .iter()
    .find_map(|p| std::fs::read_to_string(repo.path().join(p)).ok())
    .map(|s| s.trim().to_string())
}

fn run(repo: &Repository, cfg: &AppConfig, rebase: &mut Rebase<'_>) -> Result<RebaseOutcome> {
    let sig = crate::repo::signature(repo, cfg)?;
    let mut applied = 0;
    while let Some(op) = rebase.next() {
        op?;
        let paths = crate::merge::conflict_paths(repo)?;
        if !paths.is_empty() {
            return Err(BranchError::Conflict { paths });
        }
        match rebase.commit(None, &sig, None) {
            Ok(_) => applied += 1,
            // Değişiklik hedefte zaten var: adımı atla.
            Err(e) if e.code() == git2::ErrorCode::Applied => {}
            Err(e) => return Err(e.into()),
        }
    }
    let before = orig_head(repo);
    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()));
    rebase.finish(Some(&sig))?;
    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()))
        .or(branch);
    if let Some(before) = before {
        undo::record(
            repo,
            OpKind::Revert,
            format!("rebase: {applied} commit yeniden uygulandı"),
            Some(UndoData::HeadReset {
                head_before: before,
                on_branch: branch,
                return_branch: None,
            }),
        );
    }
    Ok(RebaseOutcome::Done(applied))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit_file(repo: &Repository, name: &str, body: &str, msg: &str) -> git2::Oid {
        let wd = repo.workdir().unwrap().to_path_buf();
        std::fs::write(wd.join(name), body).unwrap();
        let mut ix = repo.index().unwrap();
        ix.add_path(std::path::Path::new(name)).unwrap();
        ix.write().unwrap();
        crate::commit::commit(repo, &AppConfig::default(), msg).unwrap()
    }

    fn setup() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::tempdir().unwrap();
        let repo = crate::repo::init(dir.path().to_str().unwrap(), "main").unwrap();
        let mut c = repo.config().unwrap();
        c.set_str("user.name", "T").unwrap();
        c.set_str("user.email", "t@e.st").unwrap();
        commit_file(&repo, "f.txt", "base\n", "base");
        (dir, repo)
    }

    #[test]
    fn rebase_linear_and_with_conflict() {
        let (dir, repo) = setup();
        let cfg = AppConfig::default();
        let base = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("ozellik", &base, false).unwrap();
        commit_file(&repo, "ana.txt", "a\n", "ana ilerledi");
        crate::repo::checkout_ref(&repo, "refs/heads/ozellik").unwrap();
        commit_file(&repo, "oz.txt", "o\n", "özellik");

        assert_eq!(start(&repo, &cfg, "main").unwrap(), RebaseOutcome::Done(1));
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(head.summary(), Some("özellik"));
        assert_eq!(head.parent(0).unwrap().summary(), Some("ana ilerledi"));
        assert!(dir.path().join("ana.txt").exists());
        assert_eq!(start(&repo, &cfg, "main").unwrap(), RebaseOutcome::UpToDate);

        // Çakışmalı: aynı satır iki dalda değişti.
        crate::repo::checkout_ref(&repo, "refs/heads/main").unwrap();
        commit_file(&repo, "f.txt", "ana\n", "f ana");
        crate::repo::checkout_ref(&repo, "refs/heads/ozellik").unwrap();
        commit_file(&repo, "f.txt", "oz\n", "f oz");
        let err = start(&repo, &cfg, "main").unwrap_err();
        assert!(matches!(err, BranchError::Conflict { .. }), "{err}");
        assert_eq!(crate::repo::state_name(&repo), "rebase");
        crate::merge::resolve(&repo, "f.txt", crate::merge::ResolveChoice::Theirs).unwrap();
        // UI'daki "Tamamla" aynı yolu kullanır.
        crate::merge::commit_merge(&repo, &cfg, None).unwrap();
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        assert_eq!(repo.head().unwrap().shorthand(), Some("ozellik"));
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(head.summary(), Some("f oz"));
    }

    #[test]
    fn rebase_abort_restores_branch() {
        let (_dir, repo) = setup();
        let cfg = AppConfig::default();
        let base = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("ozellik", &base, false).unwrap();
        commit_file(&repo, "f.txt", "ana\n", "f ana");
        crate::repo::checkout_ref(&repo, "refs/heads/ozellik").unwrap();
        let tip = commit_file(&repo, "f.txt", "oz\n", "f oz");
        assert!(start(&repo, &cfg, "main").is_err());
        abort_rebase(&repo).unwrap();
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        assert_eq!(repo.head().unwrap().target(), Some(tip));
        assert_eq!(repo.head().unwrap().shorthand(), Some("ozellik"));
    }
}
