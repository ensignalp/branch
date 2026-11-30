//! Issues: listeleme (filtreli), detay, oluşturma, yorum, durum değişikliği.

use crate::error::Result;
use crate::github::client::Gh;
use crate::github::models::{GhComment, GhIssue, GhLabel};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IssueState {
    Open,
    Closed,
    All,
}

impl IssueState {
    fn as_str(&self) -> &'static str {
        match self {
            IssueState::Open => "open",
            IssueState::Closed => "closed",
            IssueState::All => "all",
        }
    }
}

/// Filtreli issue listesi. Yanıttaki Pull Request'ler ayıklanır.
pub fn list(
    gh: &Gh,
    full_name: &str,
    state: IssueState,
    labels: &[String],
    query: &str,
    page: u32,
    per_page: u32,
) -> Result<Vec<GhIssue>> {
    let labels_joined = labels.join(",");
    let mut params: Vec<(String, String)> = vec![
        ("state".into(), state.as_str().into()),
        ("page".into(), page.to_string()),
        ("per_page".into(), per_page.to_string()),
    ];
    if !labels_joined.is_empty() {
        params.push(("labels".into(), labels_joined));
    }
    if !query.is_empty() {
        params.push(("sort".into(), "updated".into()));
    }
    let refs: Vec<(&str, &str)> = params
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let issues: Vec<GhIssue> = gh.get(&format!("/repos/{full_name}/issues"), &refs)?;
    Ok(issues
        .into_iter()
        .filter(|i| i.pull_request.is_none())
        .collect())
}

pub fn get(gh: &Gh, full_name: &str, number: u64) -> Result<GhIssue> {
    gh.get(&format!("/repos/{full_name}/issues/{number}"), &[])
}

pub fn create(
    gh: &Gh,
    full_name: &str,
    title: &str,
    body: &str,
    labels: &[String],
) -> Result<GhIssue> {
    let mut payload = serde_json::json!({ "title": title, "body": body });
    if !labels.is_empty() {
        payload["labels"] = serde_json::json!(labels);
    }
    gh.post(&format!("/repos/{full_name}/issues"), &payload)
}

pub fn add_comment(gh: &Gh, full_name: &str, number: u64, body: &str) -> Result<GhComment> {
    let payload = serde_json::json!({ "body": body });
    gh.post(
        &format!("/repos/{full_name}/issues/{number}/comments"),
        &payload,
    )
}

pub fn comments(gh: &Gh, full_name: &str, number: u64) -> Result<Vec<GhComment>> {
    gh.get(
        &format!("/repos/{full_name}/issues/{number}/comments"),
        &[("per_page", "100")],
    )
}

/// Durumu değiştir (aç/kapat). Dönen issue güncel hâlidir.
pub fn set_state(gh: &Gh, full_name: &str, number: u64, open: bool) -> Result<GhIssue> {
    let payload = serde_json::json!({ "state": if open { "open" } else { "closed" } });
    gh.patch(&format!("/repos/{full_name}/issues/{number}"), &payload)
}

/// Etiketleri değiştir (tüm liste yeniden yazılır — GitHub semantiği).
pub fn set_labels(
    gh: &Gh,
    full_name: &str,
    number: u64,
    labels: &[String],
) -> Result<Vec<GhLabel>> {
    let payload = serde_json::json!({ "labels": labels });
    gh.patch(
        &format!("/repos/{full_name}/issues/{number}/labels"),
        &payload,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_strings() {
        assert_eq!(IssueState::Open.as_str(), "open");
        assert_eq!(IssueState::Closed.as_str(), "closed");
        assert_eq!(IssueState::All.as_str(), "all");
    }
}
