//! Dal birleştirme, çakışma çözümü, revert.
//!
//! Akış: `merge_branch` fast-forward yapabilir ya da birleştirmeyi indekse
//! hazırlar. Çakışma çıkarsa `Conflict` hatası döner; UI çözüm aracını açar,
//! kullanıcı her dosya için Bizim/Sizin/İkisi/Özel seçer, `resolve` yazar ve
//! `commit_merge` ile bitirir. `abort` her şeyi HEAD'e döndürür.

use crate::config::AppConfig;
use crate::error::{BranchError, Result};
use crate::undo::{self, OpKind, UndoData};
use git2::{Oid, Repository};

#[derive(Debug, Clone)]
pub struct ConflictFile {
    pub path: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
}

/// Çakışan yolların listesi (hata mesajları ve stash sonrası durum için).
pub fn conflict_paths(repo: &Repository) -> Result<Vec<String>> {
    let index = repo.index()?;
    let mut paths = Vec::new();
    for c in index.conflicts()? {
        let c = c?;
        if let Some(ours) = c.our {
            let p = String::from_utf8_lossy(&ours.path).into_owned();
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    Ok(paths)
}

/// Çakışma dosyalarını içerikleriyle listeler (üç taraflı blob'lar).
pub fn conflicts(repo: &Repository) -> Result<Vec<ConflictFile>> {
    let index = repo.index()?;
    let mut out: Vec<ConflictFile> = Vec::new();
    for c in index.conflicts()? {
        let c = c?;
        let path = c
            .our
            .as_ref()
            .or(c.their.as_ref())
            .or(c.ancestor.as_ref())
            .map(|i| String::from_utf8_lossy(&i.path).into_owned())
            .unwrap_or_default();
        if path.is_empty() || out.iter().any(|f| f.path == path) {
            continue;
        }
        let read = |stage: Option<&git2::IndexEntry>| -> Option<String> {
            stage
                .and_then(|e| repo.find_blob(e.id).ok())
                .map(|b| String::from_utf8_lossy(b.content()).into_owned())
        };
        out.push(ConflictFile {
            path,
            base: read(c.ancestor.as_ref()),
            ours: read(c.our.as_ref()),
            theirs: read(c.their.as_ref()),
        });
    }
    Ok(out)
}

/// Kaynağı HEAD'e birleştir. Fast-forward mümkünse ve `no_ff` değilse ileri sarar.
/// Çakışmasız normal birleştirmede değişiklikler indekse yazılır ve birleştirme
/// durumu başlar; kullanıcı `commit_merge` ile tamamlar.
#[derive(Debug, Clone, PartialEq)]
pub enum MergeOutcome {
    UpToDate,
    FastForwarded,
    /// Değişiklikler stage'lendi; commit_merge bekleniyor.
    Prepared,
}

pub fn merge_branch(repo: &mut Repository, source_ref: &str, no_ff: bool) -> Result<MergeOutcome> {
    if repo.state() != git2::RepositoryState::Clean {
        return Err(BranchError::msg(
            "sürmekte olan başka bir birleştirme var — önce tamamlayın veya iptal edin",
        ));
    }
    repo.head()
        .map_err(|_| BranchError::msg("boş depoda birleştirme yapılamaz — önce commit gerekli"))?;

    let obj = repo.revparse_single(source_ref)?;
    let annotated = repo.find_annotated_commit(obj.id())?;
    let source_name = source_ref.to_string();

    let (analysis, _pref) = repo.merge_analysis(&[&annotated])?;
    if analysis.is_up_to_date() {
        return Ok(MergeOutcome::UpToDate);
    }
    if analysis.is_fast_forward() && !no_ff {
        let target = annotated.id();
        let head_ref = repo.head()?;
        let local_ref = head_ref
            .name()
            .ok_or_else(|| BranchError::msg("HEAD referans adı okunamadı"))?
            .to_string();
        // Önce ağacı çıkar (taban = eski HEAD), sonra ref'i taşı. Ters sıra
        // çalışma dizinini eski içerikte bırakır.
        let commit = repo.find_commit(target)?;
        let tree = commit.tree()?;
        repo.checkout_tree(
            tree.as_object(),
            Some(&mut git2::build::CheckoutBuilder::new().safe()),
        )?;
        let mut reference = repo.find_reference(&local_ref)?;
        reference.set_target(target, "branch: fast-forward")?;
        return Ok(MergeOutcome::FastForwarded);
    }

    match repo.merge(&[&annotated], None, None) {
        Ok(()) => {
            // MERGE_MSG yaz: kullanıcı tamamla ekranında mesajı görsün.
            let msg = format!("Merge {source_name}");
            let _ = std::fs::write(repo.path().join("MERGE_MSG"), msg);
            // libgit2 1.9'dan itibaren git_merge çakışmada hata döndürmez;
            // çakışmaları indekse yazar. Buradan tespit ediyoruz.
            let paths = conflict_paths(repo)?;
            if !paths.is_empty() {
                return Err(BranchError::Conflict { paths });
            }
            Ok(MergeOutcome::Prepared)
        }
        Err(e) if e.code() == git2::ErrorCode::MergeConflict => {
            let paths = conflict_paths(repo)?;
            Err(BranchError::Conflict { paths })
        }
        Err(e) => Err(BranchError::Git(e)),
    }
}

/// Cherry-pick / revert çakışması çözüldükten sonra tek ebeveynli commit.
fn commit_single_parent(repo: &Repository, cfg: &AppConfig, message: Option<&str>) -> Result<Oid> {
    if !conflict_paths(repo)?.is_empty() {
        return Err(BranchError::msg("çözülmemiş çakışmalar var"));
    }
    let head = repo.head()?.peel_to_commit()?;
    let msg = message
        .map(strip_comments)
        .filter(|m| !m.is_empty())
        .or_else(|| {
            std::fs::read_to_string(repo.path().join("MERGE_MSG"))
                .ok()
                .map(|m| strip_comments(&m))
                .filter(|m| !m.is_empty())
        })
        .unwrap_or_else(|| "Cherry-pick".into());
    let head_before = head.id().to_string();
    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()));
    let oid = crate::commit::commit_tree(repo, cfg, &msg, &[head.id()], None)?;
    repo.cleanup_state()?;
    undo::record(
        repo,
        OpKind::Revert,
        format!("tamamlandı: {}", msg.lines().next().unwrap_or("")),
        Some(UndoData::HeadReset {
            head_before,
            on_branch: branch,
            return_branch: None,
        }),
    );
    Ok(oid)
}

/// Başka bir daldaki commit'i mevcut dala uygula (cherry-pick). Çakışmasızsa
/// orijinal mesaj ve yazarla commit'ler; çakışmada `Conflict` döner ve depo
/// cherry-pick durumunda kalır (çözüm aracı → Tamamla).
pub fn cherry_pick(repo: &Repository, cfg: &AppConfig, oid: &str) -> Result<Oid> {
    if repo.state() != git2::RepositoryState::Clean {
        return Err(BranchError::msg(
            "sürmekte olan başka bir işlem var — önce tamamlayın ya da iptal edin",
        ));
    }
    let target = Oid::from_str(oid).map_err(|e| BranchError::msg(format!("geçersiz OID: {e}")))?;
    let commit = repo.find_commit(target)?;
    if commit.parent_count() > 1 {
        return Err(BranchError::msg(
            "birleştirme commit'leri cherry-pick edilemez",
        ));
    }
    let head = repo.head()?.peel_to_commit()?;
    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()));
    match repo.cherrypick(&commit, None) {
        Ok(()) => {}
        Err(e) if e.code() == git2::ErrorCode::MergeConflict => {
            return Err(BranchError::Conflict {
                paths: conflict_paths(repo)?,
            });
        }
        Err(e) => return Err(e.into()),
    }
    let paths = conflict_paths(repo)?;
    if !paths.is_empty() {
        return Err(BranchError::Conflict { paths });
    }
    let mut index = repo.index()?;
    let tree = repo.find_tree(index.write_tree()?)?;
    let committer = crate::repo::signature(repo, cfg)?;
    let new = repo.commit(
        Some("HEAD"),
        &commit.author(),
        &committer,
        commit.message().unwrap_or(""),
        &tree,
        &[&head],
    )?;
    repo.cleanup_state()?;
    undo::record(
        repo,
        OpKind::Revert,
        format!("cherry-pick: {}", commit.summary().unwrap_or(oid)),
        Some(UndoData::HeadReset {
            head_before: head.id().to_string(),
            on_branch: branch,
            return_branch: None,
        }),
    );
    Ok(new)
}

/// git'in `commit.cleanup=strip` davranışı: `#` ile başlayan satırları at, kırp.
pub fn strip_comments(msg: &str) -> String {
    msg.lines()
        .filter(|l| !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ResolveChoice {
    Ours,
    Theirs,
    /// İkisini de art arda koy (git'in union merge davranışı).
    Both,
}

/// Tek çakışma dosyasını çöz: seçilen tarafı çalışma dizinine yaz ve indekse ekle.
pub fn resolve(repo: &Repository, path: &str, choice: ResolveChoice) -> Result<()> {
    let files = conflicts(repo)?;
    let f = files
        .into_iter()
        .find(|f| f.path == path)
        .ok_or_else(|| BranchError::msg(format!("çakışma bulunamadı: {path}")))?;
    let content = match choice {
        ResolveChoice::Ours => f.ours.unwrap_or_default(),
        ResolveChoice::Theirs => f.theirs.unwrap_or_default(),
        ResolveChoice::Both => {
            let mut s = String::new();
            if let Some(o) = &f.ours {
                s.push_str(o);
                if !o.ends_with('\n') {
                    s.push('\n');
                }
            }
            if let Some(t) = &f.theirs {
                s.push_str(t);
                if !t.ends_with('\n') {
                    s.push('\n');
                }
            }
            s
        }
    };
    resolve_custom(repo, path, content.as_bytes())
}

/// Özel içerikle çöz (UI'daki birleştirilmiş düzenleyiciden).
pub fn resolve_custom(repo: &Repository, path: &str, content: &[u8]) -> Result<()> {
    let full = repo
        .workdir()
        .ok_or_else(|| BranchError::msg("bare depo"))?
        .join(path);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(BranchError::Io)?;
    }
    std::fs::write(&full, content).map_err(BranchError::Io)?;
    let mut index = repo.index()?;
    index.add_path(std::path::Path::new(path))?;
    index.write()?;
    Ok(())
}

/// Birleştirmeyi commit'le (HEAD + MERGE_HEAD ebeveynli).
pub fn commit_merge(repo: &Repository, cfg: &AppConfig, message: Option<&str>) -> Result<Oid> {
    use git2::RepositoryState as S;
    match repo.state() {
        S::Merge => {}
        S::CherryPick | S::CherryPickSequence | S::Revert | S::RevertSequence => {
            return commit_single_parent(repo, cfg, message);
        }
        S::Rebase | S::RebaseInteractive | S::RebaseMerge => {
            crate::rebase::continue_rebase(repo, cfg)?;
            return Ok(repo.head()?.peel_to_commit()?.id());
        }
        _ => return Err(BranchError::msg("sürmekte olan birleştirme yok")),
    }
    let head_oid = repo.head()?.peel_to_commit()?.id();
    let merge_head = std::fs::read_to_string(repo.path().join("MERGE_HEAD"))
        .map_err(|_| BranchError::msg("MERGE_HEAD okunamadı"))?;
    let merge_oid = Oid::from_str(merge_head.lines().next().unwrap_or_default().trim())
        .map_err(|e| BranchError::msg(format!("MERGE_HEAD çözümlenemedi: {e}")))?;

    let msg = message
        .map(strip_comments)
        .filter(|m| !m.is_empty())
        .or_else(|| {
            std::fs::read_to_string(repo.path().join("MERGE_MSG"))
                .ok()
                .map(|m| strip_comments(&m))
                .filter(|m| !m.is_empty())
        })
        .unwrap_or_else(|| "Merge".into());

    let head_before = head_oid.to_string();
    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()));

    let oid = crate::commit::commit_tree(repo, cfg, &msg, &[head_oid, merge_oid], None)?;
    repo.cleanup_state()?;

    undo::record(
        repo,
        OpKind::MergeCommit,
        format!("birleştirme: {msg}"),
        Some(UndoData::HeadReset {
            head_before,
            on_branch: branch,
            return_branch: None,
        }),
    );
    Ok(oid)
}

/// Birleştirmeyi iptal et: indeks ve çalışma dizinini HEAD'e döndür.
/// Not: birleştirme sırasında yapılmış İLGİSİZ yerel değişiklikler de döner
/// (git merge --abort eşdeğeri kabul edilir; UI uyarı verir).
pub fn abort(repo: &Repository) -> Result<()> {
    if matches!(
        repo.state(),
        git2::RepositoryState::Rebase
            | git2::RepositoryState::RebaseInteractive
            | git2::RepositoryState::RebaseMerge
    ) {
        return crate::rebase::abort_rebase(repo);
    }
    let head_commit = repo.head()?.peel_to_commit()?;
    // git_reset committish ister; ağaç geçirilirse EPEEL hatası verir.
    repo.reset(head_commit.as_object(), git2::ResetType::Hard, None)?;
    repo.cleanup_state()?;
    Ok(())
}

/// Commit'i geri al: ters değişiklikleri indekse hazırlar, sonra otomatik
/// commit'ler. Çakışırsa Conflict döner (çözüm aracı akışı).
pub fn revert(repo: &mut Repository, cfg: &AppConfig, oid: &str) -> Result<Oid> {
    if repo.state() != git2::RepositoryState::Clean {
        return Err(BranchError::msg("birleştirme sürerken revert yapılamaz"));
    }
    let target = Oid::from_str(oid).map_err(|e| BranchError::msg(format!("geçersiz OID: {e}")))?;
    let commit = repo.find_commit(target)?;

    let head_before = repo.head()?.peel_to_commit()?.id().to_string();
    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()));

    match repo.revert(&commit, None) {
        Ok(()) => {
            // revert de çakışmayı indekse yazıp sessiz dönebilir.
            let paths = conflict_paths(repo)?;
            if !paths.is_empty() {
                return Err(BranchError::Conflict { paths });
            }
            let summary = commit.summary().unwrap_or(oid);
            let msg = format!("Revert \"{summary}\"");
            let new_oid = crate::commit::commit_tree(
                repo,
                cfg,
                &msg,
                &[repo.head()?.peel_to_commit()?.id()],
                None,
            )?;
            // revert durumunu temizle (REVERT_HEAD vb.).
            let _ = repo.cleanup_state();
            undo::record(
                repo,
                OpKind::Revert,
                format!("revert: {summary}"),
                Some(UndoData::HeadReset {
                    head_before,
                    on_branch: branch,
                    return_branch: None,
                }),
            );
            Ok(new_oid)
        }
        Err(e) if e.code() == git2::ErrorCode::MergeConflict => Err(BranchError::Conflict {
            paths: conflict_paths(repo)?,
        }),
        Err(e) => Err(BranchError::Git(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit_file(repo: &Repository, path: &str, content: &str, msg: &str) -> Oid {
        std::fs::write(repo.workdir().unwrap().join(path), content).unwrap();
        let mut ix = repo.index().unwrap();
        ix.add_path(std::path::Path::new(path)).unwrap();
        ix.write().unwrap();
        let tree = repo.find_tree(ix.write_tree().unwrap()).unwrap();
        let sig = repo.signature().unwrap();
        let parents: Vec<git2::Commit> = repo
            .head()
            .ok()
            .and_then(|h| h.peel_to_commit().ok())
            .into_iter()
            .collect();
        let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, msg, &tree, &parent_refs)
            .unwrap()
    }

    fn setup() -> (tempfile::TempDir, Repository, AppConfig) {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "T").unwrap();
        cfg.set_str("user.email", "t@e.st").unwrap();
        repo.set_head("refs/heads/main").unwrap();
        commit_file(&repo, "f.txt", "base\n", "c0");
        (dir, repo, AppConfig::default())
    }

    #[test]
    fn merge_conflict_and_resolution() {
        let (_dir, mut repo, cfg) = setup();
        // Çatallanma noktası: c0'ı main ilerlemeden önce yakala.
        let c0 = repo
            .find_branch("main", git2::BranchType::Local)
            .unwrap()
            .get()
            .target()
            .unwrap();
        // main'de değişiklik.
        commit_file(&repo, "f.txt", "bizim\n", "c1");

        // side dalı c0'dan çatallanır.
        {
            let c0_commit = repo.find_commit(c0).unwrap();
            repo.branch("side", &c0_commit, false).unwrap();
        }
        crate::repo::checkout_ref(&repo, "refs/heads/side").unwrap();
        commit_file(&repo, "f.txt", "sizin\n", "s1");
        crate::repo::checkout_ref(&repo, "refs/heads/main").unwrap();

        let err = merge_branch(&mut repo, "side", false).unwrap_err();
        let BranchError::Conflict { paths } = err else {
            panic!("çakışma beklenirdi: {err:?}")
        };
        assert_eq!(paths, vec!["f.txt".to_string()]);

        let files = conflicts(&repo).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].ours.as_deref(), Some("bizim\n"));
        assert_eq!(files[0].theirs.as_deref(), Some("sizin\n"));

        resolve(&repo, "f.txt", ResolveChoice::Theirs).unwrap();
        assert_eq!(
            std::fs::read_to_string(_dir.path().join("f.txt")).unwrap(),
            "sizin\n"
        );

        let merge_oid = commit_merge(&repo, &cfg, None).unwrap();
        let merge_commit = repo.find_commit(merge_oid).unwrap();
        assert_eq!(merge_commit.parent_count(), 2);
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
    }

    #[test]
    fn merge_abort_restores_head() {
        let (_dir, mut repo, _cfg) = setup();
        // Çatallanma noktası: c0'ı main ilerlemeden önce yakala.
        let c0 = repo
            .find_branch("main", git2::BranchType::Local)
            .unwrap()
            .get()
            .target()
            .unwrap();
        commit_file(&repo, "f.txt", "bizim\n", "c1");
        {
            let c0_commit = repo.find_commit(c0).unwrap();
            repo.branch("side", &c0_commit, false).unwrap();
        }
        crate::repo::checkout_ref(&repo, "refs/heads/side").unwrap();
        commit_file(&repo, "f.txt", "sizin\n", "s1");
        crate::repo::checkout_ref(&repo, "refs/heads/main").unwrap();

        assert!(matches!(
            merge_branch(&mut repo, "side", false),
            Err(BranchError::Conflict { .. })
        ));
        abort(&repo).unwrap();
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        assert_eq!(
            std::fs::read_to_string(_dir.path().join("f.txt")).unwrap(),
            "bizim\n"
        );
    }

    #[test]
    fn fast_forward_when_possible() {
        let (_dir, mut repo, _cfg) = setup();
        let c0 = repo
            .find_branch("main", git2::BranchType::Local)
            .unwrap()
            .get()
            .target()
            .unwrap();
        {
            let c0_commit = repo.find_commit(c0).unwrap();
            repo.branch("side", &c0_commit, false).unwrap();
        }
        crate::repo::checkout_ref(&repo, "refs/heads/side").unwrap();
        let tip = commit_file(&repo, "f.txt", "ileri\n", "s1");
        crate::repo::checkout_ref(&repo, "refs/heads/main").unwrap();

        let out = merge_branch(&mut repo, "side", false).unwrap();
        assert_eq!(out, MergeOutcome::FastForwarded);
        assert_eq!(repo.head().unwrap().target().unwrap(), tip);
        // Çalışma dizini ve indeks de yeni uca eşitlenmiş olmalı.
        assert_eq!(
            std::fs::read_to_string(_dir.path().join("f.txt")).unwrap(),
            "ileri\n"
        );
        assert!(crate::status::status(&repo).unwrap().entries.is_empty());
    }

    #[test]
    fn revert_creates_inverse_commit() {
        let (_dir, mut repo, cfg) = setup();
        let c1 = commit_file(&repo, "f.txt", "değişti\n", "c1");
        let before = repo.head().unwrap().target().unwrap();
        let revert_oid = revert(&mut repo, &cfg, &c1.to_string()).unwrap();
        assert_ne!(revert_oid, before);
        assert_eq!(
            std::fs::read_to_string(_dir.path().join("f.txt")).unwrap(),
            "base\n"
        );
        assert_eq!(
            repo.head()
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .parent_count(),
            1
        );
    }

    #[test]
    fn merge_message_comments_are_stripped() {
        assert_eq!(
            strip_comments("Merge branch 'yan'\n\n# Conflicts:\n#\tf.txt\n"),
            "Merge branch 'yan'"
        );
    }

    #[test]
    fn cherry_pick_clean_and_conflicting() {
        let (dir, repo, cfg) = setup();
        let base = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("yan", &base, false).unwrap();
        crate::repo::checkout_ref(&repo, "refs/heads/yan").unwrap();
        let clean = commit_file(&repo, "yeni.txt", "x\n", "yeni dosya");
        let clash = commit_file(&repo, "f.txt", "yan\n", "f yan");
        crate::repo::checkout_ref(&repo, "refs/heads/main").unwrap();

        cherry_pick(&repo, &cfg, &clean.to_string()).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("yeni.txt")).unwrap(),
            "x\n"
        );
        assert_eq!(
            repo.head().unwrap().peel_to_commit().unwrap().summary(),
            Some("yeni dosya")
        );

        commit_file(&repo, "f.txt", "ana\n", "f ana");
        let err = cherry_pick(&repo, &cfg, &clash.to_string()).unwrap_err();
        assert!(matches!(err, BranchError::Conflict { .. }));
        resolve(&repo, "f.txt", ResolveChoice::Theirs).unwrap();
        commit_merge(&repo, &cfg, None).unwrap();
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("f.txt")).unwrap(),
            "yan\n"
        );
    }
}
