//! GitHub REST yanıtlarının toleranslı veri modelleri.
//!
//! GitHub yanıtları zamanla alan ekler; `#[serde(default)]` sayesinde eksik
//! alanlar varsayılanla karşılanır ve uygulama kırılmaz.

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhUser {
    #[serde(default)]
    pub login: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub avatar_url: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhRepo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub full_name: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub clone_url: String,
    #[serde(default)]
    pub ssh_url: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub default_branch: String,
    #[serde(default)]
    pub pushed_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// Yeni depo oluşturma isteği.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct GhCreateRepo {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub private: bool,
    /// false: mevcut dosyaları ezme (README vb. oluşturma).
    pub auto_init: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhLabel {
    #[serde(default)]
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: String,
}

/// Issue VE Pull Request (aynı endpoint'ten gelir; `pull_request` alanı ayırt eder).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhIssue {
    #[serde(default)]
    pub id: u64,
    #[serde(default)]
    pub number: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub user: Option<GhUser>,
    #[serde(default)]
    pub labels: Vec<GhLabel>,
    #[serde(default)]
    pub comments: u64,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    /// Varsa bu bir Pull Request'tir.
    #[serde(default)]
    pub pull_request: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhComment {
    #[serde(default)]
    pub id: u64,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub user: Option<GhUser>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub html_url: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhPull {
    #[serde(default)]
    pub id: u64,
    #[serde(default)]
    pub number: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub merged: bool,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub user: Option<GhUser>,
    #[serde(default)]
    pub head: Option<GhPullRef>,
    #[serde(default)]
    pub base: Option<GhPullRef>,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhPullRef {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    #[serde(rename = "ref")]
    pub ref_name: String,
    #[serde(default)]
    pub sha: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhPullFile {
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub additions: u64,
    #[serde(default)]
    pub deletions: u64,
    /// Unified diff metni (diff.rs::parse_unified_patch ile işlenir).
    #[serde(default)]
    pub patch: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_issue_and_pr_with_missing_fields() {
        let raw = serde_json::json!({
            "number": 7,
            "title": "Hata raporu",
            "state": "open"
        });
        let issue: GhIssue = serde_json::from_value(raw).unwrap();
        assert_eq!(issue.number, 7);
        assert_eq!(issue.labels.len(), 0);
        assert!(issue.pull_request.is_none());

        let raw_pr = serde_json::json!({
            "number": 8,
            "title": "PR",
            "pull_request": {"url": "x"}
        });
        let pr: GhIssue = serde_json::from_value(raw_pr).unwrap();
        assert!(pr.pull_request.is_some());
    }

    #[test]
    fn parses_repo_and_pull_file() {
        let repo: GhRepo = serde_json::from_value(serde_json::json!({
            "full_name": "a/b", "clone_url": "https://github.com/a/b.git",
            "default_branch": "main", "private": true
        }))
        .unwrap();
        assert_eq!(repo.full_name, "a/b");
        assert!(repo.private);

        let f: GhPullFile = serde_json::from_value(serde_json::json!({
            "filename": "src/a.rs", "additions": 3, "deletions": 1,
            "patch": "@@ -1 +1 @@\n-a\n+b"
        }))
        .unwrap();
        assert_eq!(f.filename, "src/a.rs");
        assert!(f.patch.unwrap().contains("@@"));
    }
}
