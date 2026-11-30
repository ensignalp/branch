//! Pull Request'ler: listele, oluştur, dosyalar, yorumlar, inceleme, birleştir.
//!
//! v1.0 kapsamı: satır bazlı review yorumları yerine tüm-PR yorumları
//! (APPROVE / REQUEST_CHANGES / COMMENT). PR dosyaları `diff.rs`'in patch
//! ayrıştırıcısıyla UI diff görünümüne akıtılır.

use crate::diff::FileDiff;
use crate::error::Result;
use crate::github::client::Gh;
use crate::github::models::{GhComment, GhPull, GhPullFile};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PullState {
    Open,
    Closed,
    All,
}

impl PullState {
    fn as_str(&self) -> &'static str {
        match self {
            PullState::Open => "open",
            PullState::Closed => "closed",
            PullState::All => "all",
        }
    }
}

pub fn list(
    gh: &Gh,
    full_name: &str,
    state: PullState,
    page: u32,
    per_page: u32,
) -> Result<Vec<GhPull>> {
    gh.get(
        &format!("/repos/{full_name}/pulls"),
        &[
            ("state", state.as_str()),
            ("sort", "updated"),
            ("direction", "desc"),
            ("page", &page.to_string()),
            ("per_page", &per_page.to_string()),
        ],
    )
}

pub fn get(gh: &Gh, full_name: &str, number: u64) -> Result<GhPull> {
    gh.get(&format!("/repos/{full_name}/pulls/{number}"), &[])
}

/// `head` "kullanıcı:dal" ya da yalnız "dal" olabilir; aynı depodayken yeterli.
pub fn create(
    gh: &Gh,
    full_name: &str,
    title: &str,
    head: &str,
    base: &str,
    body: &str,
    draft: bool,
) -> Result<GhPull> {
    let payload = serde_json::json!({
        "title": title,
        "head": head,
        "base": base,
        "body": body,
        "draft": draft,
    });
    gh.post(&format!("/repos/{full_name}/pulls"), &payload)
}

/// PR dosyaları; `patch` alanı FileDiff modeline ayrıştırılır (UI diff görünümü).
pub fn files(gh: &Gh, full_name: &str, number: u64) -> Result<Vec<(GhPullFile, Vec<FileDiff>)>> {
    let raw: Vec<GhPullFile> = gh.get(
        &format!("/repos/{full_name}/pulls/{number}/files"),
        &[("per_page", "100")],
    )?;
    Ok(raw
        .into_iter()
        .map(|f| {
            let parsed = f
                .patch
                .as_deref()
                .map(crate::diff::parse_unified_patch)
                .unwrap_or_default();
            (f, parsed)
        })
        .collect())
}

/// Konuşma yorumları (issue endpoint'i üzerinden — GitHub PR'ları issue olarak yorumlanır).
pub fn comments(gh: &Gh, full_name: &str, number: u64) -> Result<Vec<GhComment>> {
    gh.get(
        &format!("/repos/{full_name}/issues/{number}/comments"),
        &[("per_page", "100")],
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReviewEvent {
    Approve,
    RequestChanges,
    Comment,
}

impl ReviewEvent {
    fn as_str(&self) -> &'static str {
        match self {
            ReviewEvent::Approve => "APPROVE",
            ReviewEvent::RequestChanges => "REQUEST_CHANGES",
            ReviewEvent::Comment => "COMMENT",
        }
    }
}

/// Tüm-PR incelemesi gönder (satır bazlı yorum v1.0 dışı).
pub fn create_review(
    gh: &Gh,
    full_name: &str,
    number: u64,
    event: ReviewEvent,
    body: &str,
) -> Result<()> {
    let payload = serde_json::json!({ "body": body, "event": event.as_str() });
    gh.post::<serde_json::Value>(
        &format!("/repos/{full_name}/pulls/{number}/reviews"),
        &payload,
    )?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MergeMethod {
    Merge,
    Squash,
    Rebase,
}

impl MergeMethod {
    fn as_str(&self) -> &'static str {
        match self {
            MergeMethod::Merge => "merge",
            MergeMethod::Squash => "squash",
            MergeMethod::Rebase => "rebase",
        }
    }
}

/// PR'i birleştir. 405 (birleştirilemez) anlaşılır mesaja çevrilir.
pub fn merge(
    gh: &Gh,
    full_name: &str,
    number: u64,
    method: MergeMethod,
    title: Option<&str>,
) -> Result<()> {
    let mut payload = serde_json::json!({ "merge_method": method.as_str() });
    if let Some(t) = title {
        payload["commit_title"] = serde_json::json!(t);
    }
    match gh.put(
        &format!("/repos/{full_name}/pulls/{number}/merge"),
        &payload,
    ) {
        Ok(()) => Ok(()),
        Err(crate::BranchError::Message(m)) if m.contains("HTTP 405") => {
            Err(crate::BranchError::msg(
                "PR birleştirilemiyor (çakışma ya da korumalı dal) — depo sayfasında çakışmaları kontrol edin",
            ))
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_map_to_api_names() {
        assert_eq!(ReviewEvent::Approve.as_str(), "APPROVE");
        assert_eq!(MergeMethod::Squash.as_str(), "squash");
        assert_eq!(PullState::Open.as_str(), "open");
    }
}
