//! Depo işlemleri: listeleme, oluşturma (publish), getirme.

use crate::error::Result;
use crate::github::client::Gh;
use crate::github::models::{GhCreateRepo, GhRepo};

/// Kullanıcının depoları (güncellenme sırasıyla, en yeni önce).
pub fn list(gh: &Gh, page: u32, per_page: u32) -> Result<Vec<GhRepo>> {
    gh.get(
        "/user/repos",
        &[
            ("sort", "updated"),
            ("direction", "desc"),
            ("page", &page.to_string()),
            ("per_page", &per_page.to_string()),
        ],
    )
}

/// Yeni depo oluştur (publish akışının 1. adımı).
pub fn create(gh: &Gh, req: &GhCreateRepo) -> Result<GhRepo> {
    let body = serde_json::to_value(req)
        .map_err(|e| crate::BranchError::msg(format!("istek kurulamadı: {e}")))?;
    gh.post("/user/repos", &body)
}

/// `owner/repo` bilgisi.
pub fn get(gh: &Gh, full_name: &str) -> Result<GhRepo> {
    gh.get(&format!("/repos/{full_name}"), &[])
}

/// Uzak URL'den `owner/repo` çıkarır. Desteklenen biçimler:
/// `https://<host>/owner/repo(.git)`, `git@<host>:owner/repo(.git)`,
/// `ssh://git@<host>/owner/repo(.git)`. `host` web_base'in ana makinesidir.
pub fn parse_full_name(url: &str, host: &str) -> Option<String> {
    let url = url.trim();
    let rest = if let Some(r) = url.strip_prefix(&format!("git@{host}:")) {
        r.to_string()
    } else {
        let no_scheme = url.split_once("://").map(|(_, r)| r)?;
        // kullanıcı bilgisi (x-access-token@, git@) at.
        let no_user = no_scheme
            .rsplit_once('@')
            .map(|(_, r)| r)
            .unwrap_or(no_scheme);
        no_user.strip_prefix(&format!("{host}/"))?.to_string()
    };
    let rest = rest.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = rest.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    if owner.is_empty() || repo.is_empty() || parts.next().is_some() {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

/// Yerel deponun GitHub karşılığı (`origin`, yoksa ilk uzak).
pub fn full_name_for_repo(repo: &git2::Repository, web_base: &str) -> Option<String> {
    let host = web_base
        .split_once("://")
        .map(|(_, h)| h)
        .unwrap_or(web_base)
        .trim_end_matches('/');
    let remotes = repo.remotes().ok()?;
    let mut names: Vec<String> = remotes.iter().flatten().map(|s| s.to_string()).collect();
    names.sort_by_key(|n| n != "origin");
    names
        .iter()
        .filter_map(|n| {
            repo.find_remote(n)
                .ok()
                .and_then(|r| r.url().map(|u| u.to_string()))
        })
        .find_map(|u| parse_full_name(&u, host))
}

/// GitHub Desktop tarzı tek tıkla yayınlama: GitHub'da depo oluşturur,
/// `origin` uzak adını HTTPS adresine kurar ve mevcut dalı upstream ile iter.
/// `origin` zaten varsa işlem ağa çıkmadan reddedilir.
pub fn publish(gh: &Gh, repo: &mut git2::Repository, req: &GhCreateRepo) -> Result<GhRepo> {
    if repo.find_remote("origin").is_ok() {
        return Err(crate::BranchError::msg(
            "bu deponun zaten 'origin' uzak adresi var — yayınlamak yerine İt (push) kullanın",
        ));
    }
    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()))
        .filter(|_| repo.head().map(|h| h.is_branch()).unwrap_or(false))
        .ok_or_else(|| crate::BranchError::msg("yayınlamak için en az bir commit gerekli"))?;
    let created = create(gh, req)?;
    crate::repo::set_remote(repo, "origin", &created.clone_url)?;
    if let Err(e) = crate::sync::push(repo, "origin", &branch, true, false) {
        return Err(crate::BranchError::msg(format!(
            "GitHub deposu oluşturuldu ({}) ama ilk itme başarısız: {e} — İt düğmesiyle tekrar deneyin",
            created.html_url
        )));
    }
    crate::undo::record(
        repo,
        crate::undo::OpKind::Publish,
        format!("yayınlandı: {}", created.full_name),
        None,
    );
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_remote_urls() {
        let h = "github.com";
        assert_eq!(
            parse_full_name("https://github.com/o/r.git", h).as_deref(),
            Some("o/r")
        );
        assert_eq!(
            parse_full_name("https://github.com/o/r", h).as_deref(),
            Some("o/r")
        );
        assert_eq!(
            parse_full_name("git@github.com:o/r.git", h).as_deref(),
            Some("o/r")
        );
        assert_eq!(
            parse_full_name("ssh://git@github.com/o/r.git", h).as_deref(),
            Some("o/r")
        );
        assert_eq!(
            parse_full_name("https://x-access-token@github.com/o/r/", h).as_deref(),
            Some("o/r")
        );
        assert_eq!(parse_full_name("https://gitlab.com/o/r.git", h), None);
        assert_eq!(parse_full_name("https://github.com/o", h), None);
    }

    #[test]
    fn create_request_serializes_minimally() {
        let req = GhCreateRepo {
            name: "yeni".into(),
            description: None,
            private: true,
            auto_init: false,
        };
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(v["name"], "yeni");
        assert_eq!(v["private"], true);
        assert!(v.get("description").is_none());
    }
}
