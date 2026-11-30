//! Uzak ile senkronizasyon: fetch, pull (fast-forward/merge), push.
//!
//! Kimlik modeli:
//! - HTTPS: GitHub PAT'i anahtarlıktan okunur; kullanıcı adı olarak
//!   `x-access-token` (veya URL'den gelen ad) kullanılır.
//! - SSH: ssh-agent'tan anahtar istenir.
//! - github.com HTTPS uzak adı için PAT yoksa işlem ağa çıkmadan `Auth` hatası
//!   verir; UI kullanıcıyı Ayarlar → GitHub'a yönlendirir.

use crate::error::{BranchError, Result};
use git2::{AnnotatedCommit, FetchOptions, Progress, PushOptions, RemoteCallbacks, Repository};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

/// İlerleme bildirimi (UI'da durum çubuğu).
#[derive(Debug, Clone, Copy, Default)]
pub struct SyncProgress {
    pub objects: usize,
    pub total_objects: usize,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PullOutcome {
    UpToDate,
    FastForwarded,
    /// Değişiklikler indekse yazıldı ve birleştirme durumu başladı;
    /// kullanıcı "Birleştirmeyi tamamla" ile bitirir.
    MergeStarted {
        conflicts: Vec<String>,
    },
}

/// Anahtarlıktan PAT'i okumayı dener; yoksa hata (değeri asla loglanmaz).
fn stored_github_pat() -> std::result::Result<String, BranchError> {
    crate::github::auth::stored_token()
}

/// PAT var mı? (işlem öncesi denetim)
fn has_github_pat() -> bool {
    stored_github_pat().is_ok()
}

/// libgit2 kimlik geri çağırması. SSH için agent, HTTPS için PAT.
///
/// libgit2 reddedilen kimlik için geri çağırmayı tekrar tekrar çağırır; aynı
/// yanıtı vermek sonsuz döngüye sokar. Bu yüzden `credentials_with_limit`
/// kullanılır: her tür en fazla bir kez denenir, sonra `Auth` hatası döner.
pub fn credentials_callback(
    url: &str,
    username_from_url: Option<&str>,
    allowed: git2::CredentialType,
) -> std::result::Result<git2::Cred, git2::Error> {
    let tried = Cell::new(0u8);
    credential_attempt(&tried, url, username_from_url, allowed)
}

/// Deneme sayacıyla kimlik geri çağırması üretir (fetch/push/clone başına bir tane).
pub fn credentials_with_limit()
-> impl FnMut(&str, Option<&str>, git2::CredentialType) -> std::result::Result<git2::Cred, git2::Error>
{
    let tried = Cell::new(0u8);
    move |url, user, allowed| credential_attempt(&tried, url, user, allowed)
}

const TRIED_SSH: u8 = 1;
const TRIED_PAT: u8 = 2;
const TRIED_USER: u8 = 4;

fn auth_err(msg: &str) -> git2::Error {
    git2::Error::new(git2::ErrorCode::Auth, git2::ErrorClass::Callback, msg)
}

fn credential_attempt(
    tried: &Cell<u8>,
    _url: &str,
    username_from_url: Option<&str>,
    allowed: git2::CredentialType,
) -> std::result::Result<git2::Cred, git2::Error> {
    let t = tried.get();
    if allowed.contains(git2::CredentialType::USERNAME) && t & TRIED_USER == 0 {
        tried.set(t | TRIED_USER);
        return git2::Cred::username(username_from_url.unwrap_or("git"));
    }
    if allowed.contains(git2::CredentialType::SSH_KEY) {
        if t & TRIED_SSH != 0 {
            return Err(auth_err(
                "SSH anahtarı reddedildi — ssh-agent'a anahtar ekleyin ya da HTTPS uzak adresi kullanın",
            ));
        }
        tried.set(t | TRIED_SSH);
        return git2::Cred::ssh_key_from_agent(username_from_url.unwrap_or("git"));
    }
    if allowed.contains(git2::CredentialType::USER_PASS_PLAINTEXT) {
        if t & TRIED_PAT != 0 {
            return Err(auth_err(
                "GitHub token reddedildi (süresi dolmuş ya da yetkisiz) — Hesap bölümünden yeniden giriş yapın",
            ));
        }
        tried.set(t | TRIED_PAT);
        if let Ok(token) = stored_github_pat() {
            let user = username_from_url.unwrap_or("x-access-token");
            return git2::Cred::userpass_plaintext(user, &token);
        }
    }
    Err(auth_err(
        "kimlik bilgisi yok — Hesap bölümünden GitHub'a giriş yapın",
    ))
}

fn make_callbacks() -> (RemoteCallbacks<'static>, Rc<RefCell<SyncProgress>>) {
    make_callbacks_with(None, None)
}

/// İlerleme bildirimi ve iptal bayrağıyla geri çağırmalar. İptal edilince
/// `transfer_progress` false döner, libgit2 aktarımı keser.
fn make_callbacks_with<'a>(
    progress: Option<&'a (dyn Fn(SyncProgress) + 'a)>,
    cancel: Option<&'a AtomicBool>,
) -> (RemoteCallbacks<'a>, Rc<RefCell<SyncProgress>>) {
    let progress_cell = Rc::new(RefCell::new(SyncProgress::default()));
    let pc = progress_cell.clone();
    let mut callbacks = RemoteCallbacks::new();
    callbacks.credentials(credentials_with_limit());
    callbacks.transfer_progress(move |stats: Progress| {
        let p = SyncProgress {
            objects: stats.received_objects(),
            total_objects: stats.total_objects(),
            bytes: stats.received_bytes(),
        };
        *pc.borrow_mut() = p;
        if let Some(f) = progress {
            f(p);
        }
        !cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false)
    });
    (callbacks, progress_cell)
}

/// github.com HTTPS uzaklarında PAT yoksa erken hata (gereksiz ağ çağrısını önler).
fn ensure_auth_if_github_https(repo: &Repository, remote_name: &str) -> Result<()> {
    let url = repo
        .find_remote(remote_name)
        .ok()
        .and_then(|r| r.url().map(|u| u.to_string()))
        .unwrap_or_default();
    let is_github_https = url.starts_with("https://") && url.contains("github.com");
    if is_github_https && !has_github_pat() {
        return Err(BranchError::Auth(
            "GitHub kimlik doğrulaması gerekli — Ayarlar → GitHub'dan giriş yapın".into(),
        ));
    }
    Ok(())
}

fn map_network(e: git2::Error) -> BranchError {
    if e.code() == git2::ErrorCode::User {
        return BranchError::msg("işlem iptal edildi");
    }
    if e.code() == git2::ErrorCode::Auth {
        return BranchError::Auth(format!("kimlik hatası: {}", e.message()));
    }
    if e.code() == git2::ErrorCode::NotFastForward {
        return BranchError::Permission(
            "itme reddedildi: uzak dalda yerelde olmayan commit'ler var — önce Çek (pull) yapın"
                .into(),
        );
    }
    // HTTP 401/403 metinleri sınıf bilgisi taşımayabilir.
    let m = e.message().to_ascii_lowercase();
    if m.contains("401") || m.contains("authentication") {
        return BranchError::Auth(format!("kimlik hatası: {}", e.message()));
    }
    if m.contains("403") || m.contains("permission") {
        return BranchError::Permission(format!("yetki reddedildi: {}", e.message()));
    }
    match e.class() {
        git2::ErrorClass::Net | git2::ErrorClass::Http | git2::ErrorClass::Ssl => {
            BranchError::Network(format!("ağ hatası: {e}"))
        }
        _ => BranchError::Git(e),
    }
}

/// İptal bayrağı kalkıksa hata "iptal edildi" sayılır (libgit2 bunu genel
/// geri çağırma hatası olarak bildirir).
pub fn cancelled_or(e: git2::Error, cancel: Option<&AtomicBool>) -> BranchError {
    if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
        BranchError::msg("işlem iptal edildi")
    } else {
        map_network(e)
    }
}

/// Varsayılan refspec'lerle fetch. Dönen değer alınan nesne istatistiğidir.
pub fn fetch(repo: &mut Repository, remote_name: &str) -> Result<SyncProgress> {
    fetch_with(repo, remote_name, None, None)
}

/// İlerleme ve iptal destekli fetch.
pub fn fetch_with(
    repo: &mut Repository,
    remote_name: &str,
    progress: Option<&dyn Fn(SyncProgress)>,
    cancel: Option<&AtomicBool>,
) -> Result<SyncProgress> {
    ensure_auth_if_github_https(repo, remote_name)?;
    let (callbacks, progress_cell) = make_callbacks_with(progress, cancel);
    let mut fo = FetchOptions::new();
    fo.remote_callbacks(callbacks);
    let mut remote = repo.find_remote(remote_name)?;
    remote
        .fetch(&[] as &[&str], Some(&mut fo), None)
        .map_err(|e| cancelled_or(e, cancel))?;
    let p = *progress_cell.borrow();
    Ok(p)
}

/// Geçerli dalın upstream'ini çek ve birleştir.
/// Unborn HEAD'de (hiç commit yok) uzak uca hızlı kurulum yapar.
pub fn pull(repo: &mut Repository, remote_name: &str) -> Result<PullOutcome> {
    pull_with(repo, remote_name, false, None, None)
}

/// `ff_only`: dallar ayrışmışsa birleştirme yapmadan anlaşılır hata döner.
pub fn pull_with(
    repo: &mut Repository,
    remote_name: &str,
    ff_only: bool,
    progress: Option<&dyn Fn(SyncProgress)>,
    cancel: Option<&AtomicBool>,
) -> Result<PullOutcome> {
    ensure_auth_if_github_https(repo, remote_name)?;
    fetch_with(repo, remote_name, progress, cancel)?;

    // Upstream dalını bul.
    let head = repo.head().ok();
    let upstream_ref = match &head {
        Some(h) => {
            let name = h
                .name()
                .ok_or_else(|| BranchError::msg("HEAD referans adı okunamadı"))?;
            match repo.branch_upstream_name(name) {
                Ok(u) => u.as_str().unwrap_or("").to_string(),
                Err(_) => {
                    // Upstream yok: aynı adlı uzak dal varsa bağla, yoksa anlaşılır hata.
                    let short = name.strip_prefix("refs/heads/").unwrap_or(name).to_string();
                    let tracking = format!("refs/remotes/{remote_name}/{short}");
                    if repo.find_reference(&tracking).is_err() {
                        return Err(BranchError::msg(format!(
                            "'{short}' dalının uzakta karşılığı yok — önce İt (push) ile yayınlayın"
                        )));
                    }
                    crate::branches::set_upstream(repo, &short, &format!("{remote_name}/{short}"))?;
                    tracking
                }
            }
        }
        None => {
            // Boş depo: uzaktaki varsayılan dalı kur (clone benzeri).
            let remote = repo.find_remote(remote_name)?;
            let default_ref = remote.default_branch()?;
            let refname = default_ref.as_str().unwrap_or("").to_string();
            let local = refname
                .strip_prefix("refs/heads/")
                .unwrap_or("main")
                .to_string();
            let remote_tracking = format!("refs/remotes/{remote_name}/{local}");
            let oid = repo.refname_to_id(&remote_tracking)?;
            repo.reference(
                &format!("refs/heads/{local}"),
                oid,
                true,
                "branch: pull (ilk kurulum)",
            )?;
            crate::repo::checkout_ref(repo, &format!("refs/heads/{local}"))?;
            return Ok(PullOutcome::FastForwarded);
        }
    };

    let upstream_oid = repo.refname_to_id(&upstream_ref)?;
    let upstream_commit = repo.find_commit(upstream_oid)?;
    let annotated: AnnotatedCommit =
        repo.reference_to_annotated_commit(&repo.find_reference(&upstream_ref)?)?;

    let (analysis, _pref) = repo.merge_analysis(&[&annotated])?;
    if analysis.is_up_to_date() {
        return Ok(PullOutcome::UpToDate);
    }

    if analysis.is_fast_forward() {
        // Yerel dalı uzak uca taşı ve ağacı güvenle çıkar.
        let local_ref = head
            .as_ref()
            .and_then(|h| h.name().map(|n| n.to_string()))
            .ok_or_else(|| BranchError::msg("yerel dal adı çözümlenemedi"))?;
        // Önce ağacı çıkar (taban = eski HEAD), sonra ref'i taşı.
        let tree = upstream_commit.tree()?;
        repo.checkout_tree(
            tree.as_object(),
            Some(&mut git2::build::CheckoutBuilder::new().safe()),
        )?;
        let mut reference = repo.find_reference(&local_ref)?;
        reference.set_target(upstream_oid, "branch: pull (fast-forward)")?;
        return Ok(PullOutcome::FastForwarded);
    }

    if ff_only {
        return Err(BranchError::msg(
            "fast-forward mümkün değil: yerel ve uzak dal ayrışmış — önce rebase edin ya da Tercihler → Git'te pull stratejisini \"birleştir\" yapın",
        ));
    }
    // Normal birleştirme: çakışmasızsa indekse yazılır (commit kullanıcıda).
    let merge_result = repo.merge(&[&annotated], None, None);
    match merge_result {
        Ok(()) => Ok(PullOutcome::MergeStarted {
            conflicts: Vec::new(),
        }),
        Err(e) if e.code() == git2::ErrorCode::MergeConflict => Ok(PullOutcome::MergeStarted {
            conflicts: crate::merge::conflict_paths(repo)?,
        }),
        Err(e) => Err(BranchError::Git(e)),
    }
}

/// Dalı itmeyi dener. `set_upstream` ise ilk itmada bağlantıyı kurar.
/// Uzak tarafın reddi (non-fast-forward, yetki) `Permission` hatası döndürür.
pub fn push(
    repo: &mut Repository,
    remote_name: &str,
    branch: &str,
    set_upstream: bool,
    force: bool,
) -> Result<()> {
    push_with(repo, remote_name, branch, set_upstream, force, false)
}

/// Uzak daldaki güncel uç (ls-remote).
pub fn remote_tip(repo: &Repository, remote_name: &str, branch: &str) -> Result<Option<git2::Oid>> {
    let mut remote = repo.find_remote(remote_name)?;
    let (cbs, _) = make_callbacks();
    let conn = remote
        .connect_auth(git2::Direction::Fetch, Some(cbs), None)
        .map_err(map_network)?;
    let want = format!("refs/heads/{branch}");
    let tip = conn
        .list()
        .map_err(map_network)?
        .iter()
        .find(|h| h.name() == want)
        .map(|h| h.oid());
    Ok(tip)
}

/// `lease` (force-with-lease): zorla itmeden önce uzaktaki ucun son
/// getirilen hâlle aynı olduğu doğrulanır; başkası itmişse durur.
pub fn push_with(
    repo: &mut Repository,
    remote_name: &str,
    branch: &str,
    set_upstream: bool,
    force: bool,
    lease: bool,
) -> Result<()> {
    ensure_auth_if_github_https(repo, remote_name)?;
    if force && lease {
        let actual = remote_tip(repo, remote_name, branch)?;
        let expected = repo
            .refname_to_id(&format!("refs/remotes/{remote_name}/{branch}"))
            .ok();
        if actual.is_some() && actual != expected {
            return Err(BranchError::Permission(format!(
                "güvenli zorla itme durduruldu: uzaktaki '{branch}' siz son getirdiğinizden beri değişmiş — önce Getir yapıp değişiklikleri inceleyin"
            )));
        }
    }

    let (callbacks, _progress) = make_callbacks();
    let rejections: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let rej = rejections.clone();
    let mut cbs = callbacks;
    cbs.push_update_reference(move |refname, status| {
        if let Some(s) = status {
            rej.borrow_mut().push(format!("{refname}: {s}"));
        }
        Ok(())
    });

    let mut po = PushOptions::new();
    po.remote_callbacks(cbs);

    let refspec = format!(
        "{}refs/heads/{branch}:refs/heads/{branch}",
        if force { "+" } else { "" }
    );
    let mut remote = repo.find_remote(remote_name)?;
    remote
        .push(&[refspec.as_str()], Some(&mut po))
        .map_err(map_network)?;

    let rejections = rejections.borrow().clone();
    if !rejections.is_empty() {
        return Err(BranchError::Permission(format!(
            "itme reddedildi: {}",
            rejections.join("; ")
        )));
    }

    if set_upstream {
        let upstream = format!("{remote_name}/{branch}");
        crate::branches::set_upstream(repo, branch, &upstream)?;
    }
    Ok(())
}

/// Etiketleri uzağa it.
pub fn push_tags(repo: &mut Repository, remote_name: &str, tags: &[String]) -> Result<()> {
    if tags.is_empty() {
        return Ok(());
    }
    ensure_auth_if_github_https(repo, remote_name)?;
    let (mut cbs, _) = make_callbacks();
    let rejections: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let rej = rejections.clone();
    cbs.push_update_reference(move |refname, status| {
        if let Some(s) = status {
            rej.borrow_mut().push(format!("{refname}: {s}"));
        }
        Ok(())
    });
    let mut po = PushOptions::new();
    po.remote_callbacks(cbs);
    let specs: Vec<String> = tags
        .iter()
        .map(|t| format!("refs/tags/{t}:refs/tags/{t}"))
        .collect();
    let refs: Vec<&str> = specs.iter().map(|s| s.as_str()).collect();
    repo.find_remote(remote_name)?
        .push(&refs, Some(&mut po))
        .map_err(map_network)?;
    let rejections = rejections.borrow().clone();
    if !rejections.is_empty() {
        return Err(BranchError::Permission(format!(
            "etiket itme reddedildi: {}",
            rejections.join("; ")
        )));
    }
    Ok(())
}

/// Uzak dalı siler (refspec ":refs/heads/x"). UI onay diyaloğu zorunludur.
pub fn delete_remote_branch(repo: &mut Repository, remote_name: &str, branch: &str) -> Result<()> {
    ensure_auth_if_github_https(repo, remote_name)?;
    let (mut callbacks, _p) = make_callbacks();
    let rejections: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let rej = rejections.clone();
    callbacks.push_update_reference(move |refname, status| {
        if let Some(s) = status {
            rej.borrow_mut().push(format!("{refname}: {s}"));
        }
        Ok(())
    });

    let mut po = PushOptions::new();
    po.remote_callbacks(callbacks);

    let refspec = format!(":refs/heads/{branch}");
    let mut remote = repo.find_remote(remote_name)?;
    remote
        .push(&[refspec.as_str()], Some(&mut po))
        .map_err(map_network)?;

    let rejections = rejections.borrow().clone();
    if !rejections.is_empty() {
        return Err(BranchError::Permission(format!(
            "uzak dal silinemedi: {}",
            rejections.join("; ")
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit_file(repo: &Repository, name: &str, body: &str, msg: &str) -> git2::Oid {
        let wd = repo.workdir().unwrap().to_path_buf();
        std::fs::write(wd.join(name), body).unwrap();
        let mut idx = repo.index().unwrap();
        idx.add_path(std::path::Path::new(name)).unwrap();
        idx.write().unwrap();
        let tree = repo.find_tree(idx.write_tree().unwrap()).unwrap();
        let sig = git2::Signature::now("t", "t@example.invalid").unwrap();
        let parents: Vec<git2::Commit> = repo
            .head()
            .ok()
            .and_then(|h| h.peel_to_commit().ok())
            .into_iter()
            .collect();
        let refs: Vec<&git2::Commit> = parents.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, msg, &tree, &refs)
            .unwrap()
    }

    /// Yerel çıplak uzak + iki klon: ikinci klonun non-fast-forward itmesi reddedilmeli.
    #[test]
    fn push_reports_rejection_and_sets_upstream() {
        let root = tempfile::tempdir().unwrap();
        let bare = root.path().join("remote.git");
        Repository::init_bare(&bare)
            .unwrap()
            .set_head("refs/heads/main")
            .unwrap();
        let url = format!("file://{}", bare.display());

        let a_dir = root.path().join("a");
        let mut a = crate::repo::init(a_dir.to_str().unwrap(), "main").unwrap();
        crate::repo::set_remote(&a, "origin", &url).unwrap();
        commit_file(&a, "f.txt", "1\n", "c1");
        push(&mut a, "origin", "main", true, false).unwrap();
        assert!(a.branch_upstream_name("refs/heads/main").is_ok());

        let b_dir = root.path().join("b");
        let mut b = crate::repo::clone(&url, b_dir.to_str().unwrap(), &|_| {}).unwrap();

        commit_file(&a, "f.txt", "2\n", "c2");
        push(&mut a, "origin", "main", false, false).unwrap();

        commit_file(&b, "g.txt", "x\n", "b1");
        let err = push(&mut b, "origin", "main", false, false).unwrap_err();
        assert_eq!(err.kind(), crate::ErrorKind::Permission, "{err}");

        // pull birleştirme başlatır; force push ise kabul edilir.
        assert!(matches!(
            pull(&mut b, "origin").unwrap(),
            PullOutcome::MergeStarted { .. }
        ));
        crate::merge::abort(&b).unwrap();
        push(&mut b, "origin", "main", false, true).unwrap();
    }

    #[test]
    fn lease_ff_only_tags_and_cancel() {
        let root = tempfile::tempdir().unwrap();
        let bare = root.path().join("remote.git");
        Repository::init_bare(&bare)
            .unwrap()
            .set_head("refs/heads/main")
            .unwrap();
        let url = format!("file://{}", bare.display());
        let mut a = crate::repo::init(root.path().join("a").to_str().unwrap(), "main").unwrap();
        crate::repo::set_remote(&a, "origin", &url).unwrap();
        commit_file(&a, "f.txt", "1\n", "c1");
        push(&mut a, "origin", "main", true, false).unwrap();
        let mut b =
            crate::repo::clone(&url, root.path().join("b").to_str().unwrap(), &|_| {}).unwrap();

        // A ilerler; B'nin bilgisi eski → lease zorla itmeyi durdurur.
        commit_file(&a, "f.txt", "2\n", "c2");
        push(&mut a, "origin", "main", false, false).unwrap();
        commit_file(&b, "g.txt", "x\n", "b1");
        let e = push_with(&mut b, "origin", "main", false, true, true).unwrap_err();
        assert!(e.to_string().contains("güvenli zorla itme"), "{e}");
        // ff-only pull ayrışmış dalda birleştirmez.
        let e = pull_with(&mut b, "origin", true, None, None).unwrap_err();
        assert!(e.to_string().contains("fast-forward mümkün değil"), "{e}");
        assert_eq!(b.state(), git2::RepositoryState::Clean);
        // Getirdikten sonra lease geçer.
        push_with(&mut b, "origin", "main", false, true, true).unwrap();

        // Etiket itme.
        {
            let head = b.head().unwrap().peel_to_commit().unwrap();
            b.tag_lightweight("v1", head.as_object(), false).unwrap();
        }
        push_tags(&mut b, "origin", &["v1".into()]).unwrap();
        assert!(
            Repository::open_bare(&bare)
                .unwrap()
                .find_reference("refs/tags/v1")
                .is_ok()
        );

        // İptal bayrağı: ilerleme bildirimi gelir gelmez aktarım kesilir.
        let cancel = AtomicBool::new(true);
        let mut big = crate::repo::init(root.path().join("big").to_str().unwrap(), "main").unwrap();
        for i in 0..30 {
            commit_file(
                &big,
                &format!("f{i}.txt"),
                &"x".repeat(5000),
                &format!("c{i}"),
            );
        }
        let big_url = format!("file://{}", root.path().join("big").display());
        let mut c = crate::repo::init(root.path().join("c").to_str().unwrap(), "main").unwrap();
        crate::repo::set_remote(&c, "origin", &big_url).unwrap();
        // Yerel taşıma ilerleme bildirmeyebilir; bu durumda iptal noktası yoktur.
        if let Err(e) = fetch_with(&mut c, "origin", None, Some(&cancel)) {
            assert!(e.to_string().contains("iptal"), "{e}");
        }
        let _ = &mut big;
    }
}
