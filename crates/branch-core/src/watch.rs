//! Depo dosya izleyici: çalışma dizinindeki ve `.git` içindeki değişiklikleri
//! bildirir; UI bunları geciktirip (debounce) tek yenilemeye çevirir.
//!
//! Büyük depolar için tasarım:
//! - Özyinelemeli izleme yerine yalnız `.gitignore`'a takılmayan klasörler
//!   tek tek (NonRecursive) izlenir: `node_modules`, `target` vb. hiç izlenmez.
//! - Klasör sayısı `dir_limit`'i aşarsa çalışma dizini izlenmez, yalnız
//!   `.git` (HEAD, index, refs) izlenir (`WatchMode::GitOnly`).
//! - Tarama ve izleme kurulumu ayrı bir iş parçacığında yapılır; UI beklemez.

use notify::{EventKind, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Çalışma dizininde dosya değişti → durum yenilenmeli.
    Worktree,
    /// HEAD / index / ref değişti → durum + geçmiş + dallar yenilenmeli.
    GitState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchMode {
    /// Çalışma dizini + .git izleniyor.
    Full { dirs: usize },
    /// Klasör sınırı aşıldı: yalnız .git izleniyor.
    GitOnly { dirs: usize },
}

enum Msg {
    Event(notify::Result<notify::Event>),
    Stop,
}

/// Bırakılınca (drop) izleme durur.
pub struct RepoWatcher {
    tx: mpsc::Sender<Msg>,
}

impl Drop for RepoWatcher {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
    }
}

/// İzlenecek (yok sayılmayan) klasörler; `limit`+1'e ulaşınca durur.
fn watchable_dirs(root: &Path, limit: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_exclude(true)
        .parents(true)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build();
    for entry in walker.flatten() {
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            out.push(entry.into_path());
            if out.len() > limit {
                break;
            }
        }
    }
    out
}

/// İzlemeyi başlatır. `on_mode` kurulum bitince bir kez, `on_change` her
/// olayda (iş parçacığından) çağrılır.
pub fn watch(
    workdir: &Path,
    gitdir: &Path,
    dir_limit: usize,
    watch_worktree: bool,
    on_mode: impl FnOnce(WatchMode) + Send + 'static,
    on_change: impl Fn(Change) + Send + 'static,
) -> crate::Result<RepoWatcher> {
    let (tx, rx) = mpsc::channel::<Msg>();
    let tx_events = tx.clone();
    let mut watcher = notify::recommended_watcher(move |res| {
        let _ = tx_events.send(Msg::Event(res));
    })
    .map_err(|e| crate::BranchError::msg(format!("dosya izleyici başlatılamadı: {e}")))?;

    let workdir = workdir.to_path_buf();
    let gitdir = gitdir.to_path_buf();
    std::thread::Builder::new()
        .name("branch-watch".into())
        .spawn(move || {
            // .git: HEAD/index üst düzeyde, ref'ler özyinelemeli.
            let _ = watcher.watch(&gitdir, RecursiveMode::NonRecursive);
            let _ = watcher.watch(&gitdir.join("refs"), RecursiveMode::Recursive);
            let mode = if watch_worktree {
                let dirs = watchable_dirs(&workdir, dir_limit);
                if dirs.len() > dir_limit {
                    WatchMode::GitOnly { dirs: dirs.len() }
                } else {
                    for d in &dirs {
                        let _ = watcher.watch(d, RecursiveMode::NonRecursive);
                    }
                    WatchMode::Full { dirs: dirs.len() }
                }
            } else {
                WatchMode::GitOnly { dirs: 0 }
            };
            let full = matches!(mode, WatchMode::Full { .. });
            on_mode(mode);

            while let Ok(msg) = rx.recv() {
                let ev = match msg {
                    Msg::Stop => break,
                    Msg::Event(Ok(ev)) => ev,
                    Msg::Event(Err(_)) => continue,
                };
                if matches!(ev.kind, EventKind::Access(_)) {
                    continue;
                }
                let mut change: Option<Change> = None;
                for p in &ev.paths {
                    if let Ok(rel) = p.strip_prefix(&gitdir) {
                        let first = rel
                            .components()
                            .next()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned());
                        let name = rel.to_string_lossy();
                        // Kilit ve nesne dosyaları gürültüdür.
                        if name.ends_with(".lock")
                            || matches!(first.as_deref(), Some("objects") | Some("logs"))
                        {
                            continue;
                        }
                        change = Some(Change::GitState);
                    } else if full {
                        // Yeni klasör: yok sayılmıyorsa izlemeye ekle.
                        if matches!(ev.kind, EventKind::Create(_)) && p.is_dir() {
                            for d in watchable_dirs(p, dir_limit) {
                                let _ = watcher.watch(&d, RecursiveMode::NonRecursive);
                            }
                        }
                        if change.is_none() {
                            change = Some(Change::Worktree);
                        }
                    }
                }
                if let Some(c) = change {
                    on_change(c);
                }
            }
        })
        .map_err(|e| crate::BranchError::msg(format!("izleyici iş parçacığı: {e}")))?;
    Ok(RepoWatcher { tx })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn detects_worktree_and_git_changes_and_respects_ignore() {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        std::fs::write(dir.path().join(".gitignore"), "ignored/\n").unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::create_dir_all(dir.path().join("ignored/deep")).unwrap();
        assert!(
            !watchable_dirs(dir.path(), 100)
                .iter()
                .any(|d| d.ends_with("ignored"))
        );

        let (mtx, mrx) = mpsc::channel();
        let (ctx, crx) = mpsc::channel();
        let _w = watch(
            dir.path(),
            repo.path(),
            100,
            true,
            move |m| mtx.send(m).unwrap(),
            move |c| {
                let _ = ctx.send(c);
            },
        )
        .unwrap();
        assert!(matches!(
            mrx.recv_timeout(Duration::from_secs(5)).unwrap(),
            WatchMode::Full { .. }
        ));

        std::fs::write(dir.path().join("src/a.txt"), "x").unwrap();
        let c = crx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(c, Change::Worktree);
        while crx.recv_timeout(Duration::from_millis(300)).is_ok() {}

        std::fs::write(repo.path().join("HEAD"), "ref: refs/heads/yeni\n").unwrap();
        let got: Vec<Change> =
            std::iter::from_fn(|| crx.recv_timeout(Duration::from_millis(800)).ok()).collect();
        assert!(got.contains(&Change::GitState), "{got:?}");
    }

    #[test]
    fn falls_back_to_git_only_over_limit() {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        for i in 0..20 {
            std::fs::create_dir_all(dir.path().join(format!("d{i}"))).unwrap();
        }
        let (mtx, mrx) = mpsc::channel();
        let _w = watch(
            dir.path(),
            repo.path(),
            5,
            true,
            move |m| mtx.send(m).unwrap(),
            |_| {},
        )
        .unwrap();
        assert!(matches!(
            mrx.recv_timeout(Duration::from_secs(5)).unwrap(),
            WatchMode::GitOnly { .. }
        ));
    }
}
