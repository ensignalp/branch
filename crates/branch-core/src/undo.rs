//! İşlem günlüğü (JSONL) ve geri alma.
//!
//! Kota'nın dürüst kapsam yaklaşımı: geri alınabilir işlemler kayda girer.
//! Push uzak tarafta geri alınamaz; UI bunu açıkça söyler ve revert önerir.
//! Günlük depo başına `~/.local/share/branch/ops/<key>.jsonl` dosyasında tutulur.

use crate::diff;
use crate::error::{BranchError, Result};
use git2::{Oid, Repository};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpKind {
    Commit,
    Amend,
    Stage,
    Unstage,
    Discard,
    StashPop,
    MergeCommit,
    BranchCreate,
    BranchDelete,
    TagCreate,
    TagDelete,
    Revert,
    LaneApply,
    Publish,
    Push,
    Pull,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpRecord {
    pub id: u64,
    pub ts: i64,
    pub kind: OpKind,
    pub summary: String,
    pub undo: Option<UndoData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum UndoData {
    /// HEAD'i bu commit'e soft-reset et.
    /// LaneApply geri alımında hedef dala geçip geri dönmek de gerekir.
    HeadReset {
        head_before: String,
        #[serde(default)]
        on_branch: Option<String>,
        #[serde(default)]
        return_branch: Option<String>,
    },
    /// İndeksi bu ağaca geri yükle (stage/unstage geri alımı).
    IndexTree { tree: String },
    /// Bu patch'i çalışma dizinine uygula (discard geri alımı).
    WorkdirPatch { patch: String },
    /// Referansı eski hedefine kur (dal/etiket silme geri alımı).
    RefRestore {
        reference: String,
        target: Option<String>,
    },
}

const JOURNAL_CAP: usize = 300;

fn repo_path(repo: &Repository) -> String {
    repo.workdir()
        .or_else(|| repo.path().parent())
        .unwrap_or_else(|| std::path::Path::new("."))
        .to_string_lossy()
        .trim_end_matches('/')
        .to_string()
}

pub fn journal_path(repo: &Repository) -> PathBuf {
    crate::config::ops_dir().join(format!(
        "{}.jsonl",
        crate::config::repo_key(&repo_path(repo))
    ))
}

/// Günlüğe kayıt ekle. Kayıt işlemi asıl işlemi engellememeli: hata yutulur.
pub fn record(repo: &Repository, kind: OpKind, summary: impl Into<String>, undo: Option<UndoData>) {
    let rec = OpRecord {
        id: next_id(),
        ts: chrono::Utc::now().timestamp(),
        kind,
        summary: summary.into(),
        undo,
    };
    let path = journal_path(repo);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let line = match serde_json::to_string(&rec) {
        Ok(l) => l,
        Err(_) => return,
    };
    // Sınıra ulaşınca en eski kayıtları at.
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let mut lines: Vec<&str> = existing.lines().collect();
        lines.push(&line);
        if lines.len() > JOURNAL_CAP {
            let skip = lines.len() - JOURNAL_CAP;
            let kept: Vec<&str> = lines.into_iter().skip(skip).collect();
            let _ = std::fs::write(&path, kept.join("\n") + "\n");
            return;
        }
        let _ = std::fs::write(
            &path,
            existing
                .lines()
                .chain(std::iter::once(line.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
                + "\n",
        );
        return;
    }
    let _ = std::fs::write(&path, line + "\n");
}

fn next_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    (now << 8) | (seq & 0xff)
}

/// En yeni kayıtlar önce.
pub fn list(repo: &Repository, limit: usize) -> Vec<OpRecord> {
    let path = journal_path(repo);
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut records: Vec<OpRecord> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    records.reverse();
    records.truncate(limit);
    records
}

fn remove_record(repo: &Repository, id: u64) {
    let path = journal_path(repo);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| {
            serde_json::from_str::<OpRecord>(l)
                .map(|r| r.id != id)
                .unwrap_or(true)
        })
        .collect();
    let _ = std::fs::write(&path, kept.join("\n") + "\n");
}

/// Bir kaydı geri al. Dönen değer kullanıcıya gösterilecek özet.
pub fn undo(repo: &Repository, id: u64) -> Result<String> {
    let rec = list(repo, usize::MAX)
        .into_iter()
        .find(|r| r.id == id)
        .ok_or_else(|| BranchError::msg("kayıt bulunamadı"))?;

    match rec.undo {
        None => return Err(BranchError::msg("bu işlem geri alınamaz")),
        Some(UndoData::HeadReset {
            head_before,
            on_branch,
            return_branch,
        }) => {
            let target = Oid::from_str(&head_before)
                .map_err(|e| BranchError::msg(format!("eski HEAD çözümlenemedi: {e}")))?;
            let obj = repo.find_commit(target)?.as_object().clone();
            if let Some(b) = &on_branch {
                crate::repo::checkout_ref(repo, &format!("refs/heads/{b}"))?;
            }
            repo.reset(&obj, git2::ResetType::Soft, None)?;
            if let Some(rb) = &return_branch {
                // Geri dönüş başarısızsa değişiklikler stage'li kalır; kullanıcı
                // bulunduğu daldan devam edebilir.
                let _ = crate::repo::checkout_ref(repo, &format!("refs/heads/{rb}"));
            }
        }
        Some(UndoData::IndexTree { tree }) => {
            let oid = Oid::from_str(&tree)
                .map_err(|e| BranchError::msg(format!("ağaç çözümlenemedi: {e}")))?;
            let tree = repo.find_tree(oid)?;
            let mut index = repo.index()?;
            index.read_tree(&tree)?;
            index.write()?;
        }
        Some(UndoData::WorkdirPatch { patch }) => {
            diff::apply_patch_to_workdir(repo, patch.as_bytes())?;
        }
        Some(UndoData::RefRestore { reference, target }) => match target {
            Some(t) => {
                let oid = Oid::from_str(&t)
                    .map_err(|e| BranchError::msg(format!("referans hedefi çözümlenemedi: {e}")))?;
                repo.reference(&reference, oid, true, "branch: undo")?;
            }
            None => {
                repo.find_reference(&reference)?.delete()?;
            }
        },
    }

    remove_record(repo, id);
    Ok(rec.summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "Test").unwrap();
        cfg.set_str("user.email", "t@e.st").unwrap();
        std::fs::write(dir.path().join("f.txt"), "a\n").unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(std::path::Path::new("f.txt")).unwrap();
        index.write().unwrap();
        {
            let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
            let sig = repo.signature().unwrap();
            repo.commit(Some("HEAD"), &sig, &sig, "ilk", &tree, &[])
                .unwrap();
        }
        (dir, repo)
    }

    #[test]
    fn record_list_undo_roundtrip() {
        let (_dir, repo) = repo();
        assert!(list(&repo, 10).is_empty());

        let head = repo.head().unwrap();
        let tree_id = head.peel_to_commit().unwrap().tree_id().to_string();
        record(
            &repo,
            OpKind::Stage,
            "2 dosya stage'lendi",
            Some(UndoData::IndexTree { tree: tree_id }),
        );
        record(&repo, OpKind::Commit, "işleme yapıldı", None);
        let records = list(&repo, 10);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].summary, "işleme yapıldı"); // en yeni önce

        let id = records[1].id;
        let done = undo(&repo, id).unwrap();
        assert_eq!(done, "2 dosya stage'lendi");
        assert_eq!(list(&repo, 10).len(), 1);
    }
}
