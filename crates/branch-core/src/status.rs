//! Çalışma dizini durumu: staged/unstaged dosya listesi, dal ve upstream bilgisi.

use crate::diff::{self, ChangeKind, DiffSide};
use crate::error::Result;
use git2::{Repository, Status};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: String,
    pub old_path: Option<String>,
    pub kind: ChangeKind,
    /// head→index tarafında değişiklik var
    pub staged: bool,
    /// index→workdir tarafında değişiklik var (takipsiz dahil)
    pub workdir: bool,
    pub staged_plus: usize,
    pub staged_minus: usize,
    pub workdir_plus: usize,
    pub workdir_minus: usize,
}

#[derive(Debug, Clone)]
pub struct RepoStatus {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub in_merge: bool,
    pub state: String,
    pub merge_msg: Option<String>,
    pub entries: Vec<FileEntry>,
}

fn kind_from_status(s: Status) -> ChangeKind {
    if s.is_conflicted() {
        ChangeKind::Conflicted
    } else if s.is_index_new() || s.is_wt_new() {
        ChangeKind::New
    } else if s.is_index_deleted() || s.is_wt_deleted() {
        ChangeKind::Deleted
    } else if s.is_index_renamed() || s.is_wt_renamed() {
        ChangeKind::Renamed
    } else if s.is_index_typechange() || s.is_wt_typechange() {
        ChangeKind::TypeChange
    } else {
        ChangeKind::Modified
    }
}

/// Durum satırlarının +/- sayıları hesaplanmasın (çok büyük değişiklik setleri).
const COUNT_LIMIT: usize = 400;

pub fn status(repo: &Repository) -> Result<RepoStatus> {
    status_with_limit(repo, COUNT_LIMIT)
}

/// `count_limit` üstü değişiklikte +/- sayıları hesaplanmaz (büyük depolar).
pub fn status_with_limit(repo: &Repository, count_limit: usize) -> Result<RepoStatus> {
    let mut opts = git2::StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .renames_head_to_index(true)
        .include_ignored(false);
    let statuses = repo.statuses(Some(&mut opts))?;

    let mut entries: Vec<FileEntry> = Vec::new();
    for entry in statuses.iter() {
        let s = entry.status();
        if s.is_ignored() {
            continue;
        }
        let staged = s.is_index_new()
            || s.is_index_modified()
            || s.is_index_deleted()
            || s.is_index_renamed()
            || s.is_index_typechange();
        let workdir = s.is_wt_new()
            || s.is_wt_modified()
            || s.is_wt_deleted()
            || s.is_wt_renamed()
            || s.is_wt_typechange();
        let conflicted = s.is_conflicted();
        if !staged && !workdir && !conflicted {
            continue;
        }

        let h2i = entry.head_to_index();
        let i2w = entry.index_to_workdir();
        let path = h2i
            .as_ref()
            .and_then(|d| d.new_file().path().map(|p| p.to_string_lossy().to_string()))
            .or_else(|| {
                i2w.as_ref()
                    .and_then(|d| d.new_file().path().map(|p| p.to_string_lossy().to_string()))
            })
            .unwrap_or_default();
        let old_path = h2i
            .as_ref()
            .and_then(|d| d.old_file().path().map(|p| p.to_string_lossy().to_string()))
            .or_else(|| {
                i2w.as_ref()
                    .and_then(|d| d.old_file().path().map(|p| p.to_string_lossy().to_string()))
            });
        if path.is_empty() {
            continue;
        }

        entries.push(FileEntry {
            path,
            old_path: old_path.filter(|o| !o.is_empty()),
            kind: kind_from_status(s),
            staged,
            workdir,
            staged_plus: 0,
            staged_minus: 0,
            workdir_plus: 0,
            workdir_minus: 0,
        });
    }

    // +/- sayıları (yalnızca makul boyutta değişiklik setlerinde).
    if entries.len() < count_limit {
        let staged_counts: HashMap<String, (usize, usize)> =
            diff::line_counts(repo, DiffSide::Staged)?;
        let workdir_counts: HashMap<String, (usize, usize)> =
            diff::line_counts(repo, DiffSide::Unstaged)?;
        for e in &mut entries {
            if let Some((p, m)) = staged_counts.get(&e.path) {
                e.staged_plus = *p;
                e.staged_minus = *m;
            }
            if let Some((p, m)) = workdir_counts.get(&e.path) {
                e.workdir_plus = *p;
                e.workdir_minus = *m;
            }
        }
    }

    let state = crate::repo::state_name(repo);
    let merge_msg = if repo.state() != git2::RepositoryState::Clean {
        std::fs::read_to_string(repo.path().join("MERGE_MSG")).ok()
    } else {
        None
    };

    let head = repo.head().ok();
    let branch = head
        .as_ref()
        .map(|h| h.shorthand().unwrap_or("HEAD").to_string());
    let upstream = head
        .as_ref()
        .and_then(|h| h.shorthand())
        .and_then(|name| repo.find_branch(name, git2::BranchType::Local).ok())
        .and_then(|b| b.upstream().ok())
        .and_then(|u| u.name().ok().flatten().map(|n| n.to_string()));
    let (ahead, behind) = crate::repo::ahead_behind(repo).unwrap_or((0, 0));

    Ok(RepoStatus {
        branch,
        upstream,
        ahead,
        behind,
        in_merge: repo.state() != git2::RepositoryState::Clean,
        state,
        merge_msg,
        entries,
    })
}
