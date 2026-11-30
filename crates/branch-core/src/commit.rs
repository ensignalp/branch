//! Commit oluşturma ve amend. Merge/rebase ortamındayken reddedilir;
//! kullanıcı "Birleştirmeyi tamamla" akışına yönlendirilir (merge.rs).

use crate::config::AppConfig;
use crate::error::{BranchError, Result};
use crate::undo::{self, OpKind, UndoData};
use git2::{Oid, Repository};

/// Ortak ağaç-yazma yardımcısı: indeksten ağaç üretir.
/// Merge durumunda indeks çakışmalıysa `write_tree` hata verir; mesajı netleştirir.
fn tree_from_index(repo: &Repository) -> Result<git2::Tree<'_>> {
    let oid = repo.index()?.write_tree().map_err(|e| {
        BranchError::msg(format!(
            "indeks tamamlanmamış (çakışma kalmış olabilir): {e}"
        ))
    })?;
    Ok(repo.find_tree(oid)?)
}

/// Verilen ebeveynlerle commit yazar; günlük kaydı ve durum denetimi YOKTUR.
/// `commit()`, `merge::commit_merge()` ve `lanes::apply_lane()` tarafından paylaşılır.
pub fn commit_tree(
    repo: &Repository,
    cfg: &AppConfig,
    message: &str,
    parents: &[Oid],
    update_head_to: Option<&str>,
) -> Result<Oid> {
    let message = message.trim();
    if message.is_empty() {
        return Err(BranchError::msg("commit mesajı boş olamaz"));
    }
    let sig = crate::repo::signature(repo, cfg)?;
    let tree = tree_from_index(repo)?;
    let parent_commits: Vec<git2::Commit> = parents
        .iter()
        .map(|o| repo.find_commit(*o))
        .collect::<std::result::Result<_, _>>()?;
    let parents_ref: Vec<&git2::Commit> = parent_commits.iter().collect();

    let head_ref: Option<String> = match update_head_to {
        Some(r) => Some(r.to_string()),
        None => repo
            .head()
            .ok()
            .and_then(|h| h.name().map(|n| n.to_string())),
    };
    // Unborn HEAD'de referans adı yoktur; "HEAD" geçilince libgit2
    // HEAD'in gösterdiği dala (refs/heads/<varsayılan>) yazar.
    let head_ref = head_ref.unwrap_or_else(|| "HEAD".to_string());

    // libgit2, var olan bir dalı güncellerken yeni commit'in ilk ebeveyninin
    // dal ucu olmasını şart koşar. Amend'de ebeveynler korunduğundan (veya kök
    // commit'te hiç ebeveyn olmadığından) bu şart bozulur ve "current tip is
    // not the first parent" hatası gelir. Böyle durumlarda commit nesnesini
    // referanssız oluştur, sonra dalı elle taşı.
    let tip = repo
        .find_reference(&head_ref)
        .ok()
        .and_then(|r| r.peel_to_commit().ok())
        .map(|c| c.id());
    let rewrites_ref = match tip {
        Some(tip) => parents.first().map(|p| *p != tip).unwrap_or(true),
        None => false,
    };
    let oid = if rewrites_ref {
        let oid = repo.commit(None, &sig, &sig, message, &tree, &parents_ref)?;
        match repo.find_reference(&head_ref) {
            // force: yeni commit eski ucun yerini alır (amend geri sarar).
            Ok(mut r) => r.set_target(oid, "branch: amend")?,
            Err(_) => repo.reference(&head_ref, oid, true, "branch: amend")?,
        };
        oid
    } else {
        repo.commit(
            Some(head_ref.as_str()),
            &sig,
            &sig,
            message,
            &tree,
            &parents_ref,
        )?
    };
    Ok(oid)
}

/// Normal commit: HEAD ebeveynli, işlem günlüklü.
pub fn commit(repo: &Repository, cfg: &AppConfig, message: &str) -> Result<Oid> {
    ensure_clean_state(repo, "commit")?;

    let head = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    let parents: Vec<Oid> = head.iter().map(|c| c.id()).collect();
    let head_before: Option<String> = head.as_ref().map(|c| c.id().to_string());
    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()));

    let oid = commit_tree(repo, cfg, message, &parents, None)?;

    if let Some(before) = head_before {
        // İlk commit geri alınamaz (geri dönecek HEAD yok); sonrakiler soft-reset ile.
        undo::record(
            repo,
            OpKind::Commit,
            format!("commit: {}", message.lines().next().unwrap_or("")),
            Some(UndoData::HeadReset {
                head_before: before,
                on_branch: branch,
                return_branch: None,
            }),
        );
    } else {
        undo::record(repo, OpKind::Commit, format!("commit: {message}"), None);
    }
    Ok(oid)
}

/// Son commit'i değiştir (amend): ağaç güncel indeksten, ebeveynler korunur.
/// Merge commit'i amend edilirse birden çok ebeveyn korunur.
pub fn amend(repo: &Repository, cfg: &AppConfig, message: Option<&str>) -> Result<Oid> {
    ensure_clean_state(repo, "amend")?;

    let head_commit = repo
        .head()?
        .peel_to_commit()
        .map_err(|_| BranchError::msg("amend için en az bir commit gerekli"))?;
    let head_before = head_commit.id().to_string();
    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()));
    let parents: Vec<Oid> = head_commit.parent_ids().collect();
    let msg = message
        .map(|m| m.to_string())
        .unwrap_or_else(|| head_commit.message().unwrap_or("").to_string());

    let oid = commit_tree(repo, cfg, &msg, &parents, None)?;

    undo::record(
        repo,
        OpKind::Amend,
        format!("amend: {}", msg.lines().next().unwrap_or("")),
        Some(UndoData::HeadReset {
            head_before,
            on_branch: branch,
            return_branch: None,
        }),
    );
    Ok(oid)
}

/// GitButler tarzı "commit'e bırak": `paths` dosyalarındaki çalışma dizini
/// değişikliklerini (HEAD'e göre) geçmişteki `target` commit'ine katar ve
/// sonraki commit'leri yeniden yazar. `target == HEAD` ise amend'e eşdeğerdir.
///
/// Güvenlik: yalnızca HEAD'den `target`'a kadar doğrusal (birleştirmesiz)
/// geçmişte çalışır; herhangi bir adım çakışırsa hiçbir ref değiştirilmeden
/// hata döner. Başarılı olursa eski HEAD geri alma günlüğüne yazılır.
pub fn absorb_into_commit(repo: &Repository, target: &str, paths: &[String]) -> Result<Oid> {
    ensure_clean_state(repo, "commit'e bırakma")?;
    if paths.is_empty() {
        return Err(BranchError::msg("bırakılacak dosya yok"));
    }
    let head_ref = repo
        .head()
        .map_err(|_| BranchError::msg("boş depoda commit yok"))?;
    let branch_ref = head_ref
        .name()
        .filter(|n| n.starts_with("refs/heads/"))
        .ok_or_else(|| BranchError::msg("ayrık HEAD üzerinde commit'e bırakılamaz"))?
        .to_string();
    let head = head_ref.peel_to_commit()?;
    let target_oid =
        Oid::from_str(target).or_else(|_| repo.revparse_single(target).map(|o| o.id()))?;

    // HEAD → target zinciri (ilk ebeveyn, birleştirmesiz).
    let mut chain: Vec<git2::Commit> = Vec::new(); // target'tan sonra gelenler, yeniden eskiye
    let mut cur = head.clone();
    loop {
        if cur.id() == target_oid {
            break;
        }
        if cur.parent_count() != 1 {
            return Err(BranchError::msg(
                "hedef commit, HEAD'in doğrusal geçmişinde değil (arada birleştirme var)",
            ));
        }
        chain.push(cur.clone());
        cur = cur.parent(0)?;
    }
    let target_commit = cur;
    if target_commit.parent_count() > 1 {
        return Err(BranchError::msg(
            "birleştirme commit'ine değişiklik bırakılamaz",
        ));
    }

    // Seçili yolların HEAD → çalışma dizini farkı (takipsizler dahil).
    let mut opts = git2::DiffOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .show_untracked_content(true);
    for p in paths {
        opts.pathspec(p);
    }
    opts.disable_pathspec_match(true);
    let diff = repo.diff_tree_to_workdir_with_index(Some(&head.tree()?), Some(&mut opts))?;
    if diff.deltas().len() == 0 {
        return Err(BranchError::msg(
            "seçili dosyalarda HEAD'e göre değişiklik yok",
        ));
    }

    let new_target_tree = {
        let idx = repo
            .apply_to_tree(&target_commit.tree()?, &diff, None)
            .map_err(|e| {
                BranchError::msg(format!(
                    "değişiklik bu commit'e uygulanamıyor: {}",
                    e.message()
                ))
            })?;
        let mut idx = idx;
        repo.find_tree(idx.write_tree_to(repo)?)?
    };
    let parents: Vec<git2::Commit> = target_commit.parents().collect();
    let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
    let mut new_tip = repo.commit(
        None,
        &target_commit.author(),
        &target_commit.committer(),
        target_commit.message().unwrap_or(""),
        &new_target_tree,
        &parent_refs,
    )?;

    // Sonraki commit'leri yeni tabana yeniden uygula (eskiden yeniye).
    for c in chain.iter().rev() {
        let onto = repo.find_commit(new_tip)?;
        let mut idx = repo.cherrypick_commit(c, &onto, 0, None)?;
        if idx.has_conflicts() {
            return Err(BranchError::msg(format!(
                "{} commit'i yeniden uygulanırken çakışma çıktı — işlem iptal edildi, hiçbir şey değişmedi",
                &c.id().to_string()[..7]
            )));
        }
        let tree = repo.find_tree(idx.write_tree_to(repo)?)?;
        new_tip = repo.commit(
            None,
            &c.author(),
            &c.committer(),
            c.message().unwrap_or(""),
            &tree,
            &[&onto],
        )?;
    }

    repo.find_reference(&branch_ref)?
        .set_target(new_tip, "branch: commit'e bırak")?;
    // İndeksteki bu yolları yeni HEAD ile eşitle; çalışma dizini zaten içeriyor.
    let new_head = repo.find_commit(new_tip)?;
    repo.reset_default(Some(new_head.as_object()), paths.iter())?;

    let short = &target_oid.to_string()[..7];
    undo::record(
        repo,
        OpKind::Amend,
        format!("{} dosya {short} commit'ine bırakıldı", paths.len()),
        Some(UndoData::HeadReset {
            head_before: head.id().to_string(),
            on_branch: branch_ref
                .strip_prefix("refs/heads/")
                .map(|s| s.to_string()),
            return_branch: None,
        }),
    );
    Ok(new_tip)
}

/// Birleştirme/rebase ortamındayken normal commit reddedilir.
fn ensure_clean_state(repo: &Repository, what: &str) -> Result<()> {
    if repo.state() != git2::RepositoryState::Clean {
        return Err(BranchError::msg(format!(
            "sürmekte olan bir birleştirme var — {what} yerine 'Birleştirmeyi tamamla' kullanın"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Repository, AppConfig) {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "T").unwrap();
        cfg.set_str("user.email", "t@e.st").unwrap();
        let app = AppConfig::default();
        (dir, repo, app)
    }

    #[test]
    fn commit_and_amend() {
        let (dir, repo, cfg) = setup();
        std::fs::write(dir.path().join("a.txt"), "1\n").unwrap();
        let mut ix = repo.index().unwrap();
        ix.add_path(std::path::Path::new("a.txt")).unwrap();
        ix.write().unwrap();

        let oid = commit(&repo, &cfg, "ilk\n\ngövde").unwrap();
        assert_eq!(repo.head().unwrap().peel_to_commit().unwrap().id(), oid);
        assert_eq!(repo.head().unwrap().shorthand().unwrap(), "master");

        std::fs::write(dir.path().join("a.txt"), "2\n").unwrap();
        let mut ix = repo.index().unwrap();
        ix.add_path(std::path::Path::new("a.txt")).unwrap();
        ix.write().unwrap();
        let oid2 = amend(&repo, &cfg, Some("ilk (düzenlendi)")).unwrap();
        assert_ne!(oid, oid2);
        assert_eq!(
            repo.head()
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .parent_count(),
            0
        );
        assert_eq!(
            repo.head()
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .message()
                .unwrap(),
            "ilk (düzenlendi)"
        );
    }

    #[test]
    fn empty_message_rejected() {
        let (_dir, repo, cfg) = setup();
        assert!(commit(&repo, &cfg, "   ").is_err());
    }

    #[test]
    fn absorb_into_older_commit_rewrites_history() {
        let (dir, repo, cfg) = setup();
        let add = |name: &str, body: &str| {
            std::fs::write(dir.path().join(name), body).unwrap();
            let mut ix = repo.index().unwrap();
            ix.add_path(std::path::Path::new(name)).unwrap();
            ix.write().unwrap();
        };
        add("a.txt", "a1\n");
        let c1 = commit(&repo, &cfg, "c1").unwrap();
        add("b.txt", "b1\n");
        commit(&repo, &cfg, "c2").unwrap();

        // a.txt değişikliği c1'e, kirli c.txt ise yerinde kalmalı.
        std::fs::write(dir.path().join("a.txt"), "a2\n").unwrap();
        std::fs::write(dir.path().join("c.txt"), "yeni\n").unwrap();
        let tip = absorb_into_commit(&repo, &c1.to_string(), &["a.txt".into()]).unwrap();

        let head = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(head.id(), tip);
        assert_eq!(head.summary(), Some("c2"));
        let new_c1 = head.parent(0).unwrap();
        assert_eq!(new_c1.summary(), Some("c1"));
        let blob = new_c1
            .tree()
            .unwrap()
            .get_path(std::path::Path::new("a.txt"))
            .unwrap()
            .id();
        assert_eq!(repo.find_blob(blob).unwrap().content(), b"a2\n");

        let st = crate::status::status(&repo).unwrap();
        assert_eq!(st.entries.len(), 1, "{:?}", st.entries);
        assert_eq!(st.entries[0].path, "c.txt");

        // Geri al → eski HEAD.
        let id = crate::undo::list(&repo, 1)[0].id;
        crate::undo::undo(&repo, id).unwrap();
        assert_eq!(
            repo.head()
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .parent(0)
                .unwrap()
                .id(),
            c1
        );
    }
}
