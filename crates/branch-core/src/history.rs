//! Commit geçmişi ve graf yerleşimi.
//!
//! `compute_graph` saf bir fonksiyondur: yeni→eski sıralı commit listesinden
//! her satır için kulvar (lane) numarası, giriş/çıkış hatları ve ebeveyn
//! bağlantı eğrilerini üretir. UI bu veriyle DrawingArea üzerinde çizim yapar.

use crate::error::Result;
use git2::{Oid, Repository, Sort};

#[derive(Debug, Clone)]
pub struct CommitInfo {
    pub oid: String,
    pub short: String,
    /// İlk satır.
    pub summary: String,
    pub message: String,
    pub author: String,
    pub email: String,
    /// Unix epoch (saniye).
    pub time: i64,
    pub parents: Vec<String>,
}

impl CommitInfo {
    pub fn from_commit(c: &git2::Commit) -> Self {
        let oid = c.id().to_string();
        let short = oid[..7.min(oid.len())].to_string();
        let msg = c.message().unwrap_or("").to_string();
        CommitInfo {
            oid,
            short,
            summary: msg.lines().next().unwrap_or("").to_string(),
            message: msg,
            author: c.author().name().unwrap_or("").to_string(),
            email: c.author().email().unwrap_or("").to_string(),
            time: c.time().seconds(),
            parents: c.parent_ids().map(|p| p.to_string()).collect(),
        }
    }
}

/// Geçmişi yeni→eski sırayla döndürür. Boş depoda boş vektör.
pub fn history(repo: &Repository, limit: usize) -> Result<Vec<CommitInfo>> {
    let mut walk = repo.revwalk()?;
    walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
    let head_ok = walk.push_head().is_ok();
    if !head_ok {
        // Boş depo: yürünecek commit yok.
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for oid in walk.take(limit) {
        let oid = oid?;
        let commit = repo.find_commit(oid)?;
        out.push(CommitInfo::from_commit(&commit));
    }
    Ok(out)
}

/// Arama: mesaj, yazar, e-posta ya da SHA önekinde (büyük/küçük harf duyarsız).
/// HEAD'den geriye `scan` commit taranır, en fazla `limit` sonuç döner.
pub fn search(
    repo: &Repository,
    query: &str,
    scan: usize,
    limit: usize,
) -> Result<Vec<CommitInfo>> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return history(repo, limit);
    }
    let mut walk = repo.revwalk()?;
    walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
    if walk.push_head().is_err() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for oid in walk.take(scan) {
        let c = repo.find_commit(oid?)?;
        let info = CommitInfo::from_commit(&c);
        if info.oid.starts_with(&q)
            || info.message.to_lowercase().contains(&q)
            || info.author.to_lowercase().contains(&q)
            || info.email.to_lowercase().contains(&q)
        {
            out.push(info);
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

/// Bir dosyayı değiştiren commit'ler (ilk ebeveyne göre; yeniden eskiye).
pub fn file_history(
    repo: &Repository,
    path: &str,
    scan: usize,
    limit: usize,
) -> Result<Vec<CommitInfo>> {
    let mut walk = repo.revwalk()?;
    walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
    if walk.push_head().is_err() {
        return Ok(Vec::new());
    }
    let p = std::path::Path::new(path);
    let mut out = Vec::new();
    for oid in walk.take(scan) {
        let c = repo.find_commit(oid?)?;
        let here = c.tree()?.get_path(p).ok().map(|e| e.id());
        let before = c
            .parents()
            .next()
            .and_then(|par| par.tree().ok())
            .and_then(|t| t.get_path(p).ok().map(|e| e.id()));
        if here != before {
            out.push(CommitInfo::from_commit(&c));
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

/// Tek commit'in bilgisi (detay paneli).
pub fn commit_info(repo: &Repository, oid: &str) -> Result<CommitInfo> {
    let oid = Oid::from_str(oid).map_err(|e| BranchError::msg(format!("geçersiz OID: {e}")))?;
    let c = repo.find_commit(oid)?;
    Ok(CommitInfo::from_commit(&c))
}

use crate::error::BranchError;

/// Commit'in ilk ebeveynine göre değiştirdiği dosyalar (detay paneli diff'i).
pub fn commit_files(repo: &Repository, oid: &str) -> Result<Vec<crate::diff::FileDiff>> {
    let oid = Oid::from_str(oid).map_err(|e| BranchError::msg(format!("geçersiz OID: {e}")))?;
    let c = repo.find_commit(oid)?;
    let parent_tree = c.parents().next().map(|p| p.tree()).transpose()?;
    let mut opts = git2::DiffOptions::new();
    let mut diff =
        repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&c.tree()?), Some(&mut opts))?;
    diff.find_similar(None)?;
    crate::diff::collect_diff(&diff)
}

/// OID → üzerindeki dal/etiket adları (graf satırı rozetleri).
pub fn ref_labels(repo: &Repository) -> std::collections::HashMap<String, Vec<String>> {
    let mut map: std::collections::HashMap<String, Vec<String>> = Default::default();
    if let Ok(refs) = repo.references() {
        for r in refs.flatten() {
            let Some(name) = r.shorthand().map(|s| s.to_string()) else {
                continue;
            };
            if r.name().is_some_and(|n| n.ends_with("/HEAD")) {
                continue;
            }
            let Ok(c) = r.peel_to_commit() else { continue };
            let label = if r.is_tag() {
                format!("🏷 {name}")
            } else {
                name
            };
            map.entry(c.id().to_string()).or_default().push(label);
        }
    }
    map
}

/// Grafik satırı: bir commit'in kapladığı kulvar ve komşu bağlantıları.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphRow {
    /// Commit'in noktası.
    pub lane: usize,
    /// Satırın üstünden süren aktif hatlar (indeks = kulvar).
    pub before: Vec<bool>,
    /// Satırın altına süren aktif hatlar.
    pub after: Vec<bool>,
    /// (commit kulvarı → ebeveyn kulvarı) bağlantıları. Düz çizgi için from == to.
    pub edges: Vec<(usize, usize)>,
}

impl GraphRow {
    fn lane_count(&self) -> usize {
        self.before.len().max(self.after.len())
    }
}

/// Yeni→eski commit listesinden graf yerleşimi üretir.
///
/// Kurallar (gitk/GitButler geleneği):
/// - Aktif kulvarlar `Vec<Option<parent_oid>>` olarak taşınır.
/// - Commit kendi OID'sinin beklediği kulvarda nokta koyar; bulunamazsa yeni
///   kulvar açılır (roots, off-branch durumları).
/// - Ebeveyn yoksa hat o kulvarda biter.
/// - Ebeveyn zaten başka kulvarda bekliyorsa oraya eğri çizilir; değilse boş
///   kulvara (tercihen aynı kulvara) yerleştirilir.
pub fn compute_graph(commits: &[CommitInfo]) -> Vec<GraphRow> {
    let mut active: Vec<Option<String>> = Vec::new();
    let mut rows = Vec::with_capacity(commits.len());

    for c in commits {
        let before: Vec<bool> = active.iter().map(|s| s.is_some()).collect();

        // Commit'in kulvarını bul ya da aç.
        let lane = match active
            .iter()
            .position(|s| s.as_deref() == Some(c.oid.as_str()))
        {
            Some(l) => l,
            None => {
                active.push(Some(c.oid.clone()));
                active.len() - 1
            }
        };
        active[lane] = None;

        let mut edges = Vec::new();
        for (i, parent) in c.parents.iter().enumerate() {
            match active
                .iter()
                .position(|s| s.as_deref() == Some(parent.as_str()))
            {
                Some(existing) => {
                    // Ebeveyn zaten bir kulvarda: eğri.
                    if i == 0 && existing == lane {
                        edges.push((lane, lane));
                    } else if existing != lane {
                        edges.push((lane, existing));
                    } else {
                        edges.push((lane, lane));
                    }
                }
                None => {
                    // Boş kulvar ara; ilk ebeveyn için commit'in kendi kulvarı
                    // önceliklidir (düz hat devam eder).
                    let target = if i == 0 && active[lane].is_none() {
                        lane
                    } else {
                        active.iter().position(|s| s.is_none()).unwrap_or_else(|| {
                            active.push(None);
                            active.len() - 1
                        })
                    };
                    active[target] = Some(parent.clone());
                    edges.push((lane, target));
                }
            }
        }

        let after: Vec<bool> = active.iter().map(|s| s.is_some()).collect();
        rows.push(GraphRow {
            lane,
            before,
            after,
            edges,
        });
    }

    // Kuyruktaki boş kulvarları kırp (yerleşim tutarlılığı için).
    let max = rows.iter().map(GraphRow::lane_count).max().unwrap_or(0);
    for r in &mut rows {
        r.before.resize(max, false);
        r.after.resize(max, false);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(oid: &str, parents: &[&str]) -> CommitInfo {
        CommitInfo {
            oid: oid.into(),
            short: oid.chars().take(7).collect(),
            summary: oid.into(),
            message: String::new(),
            author: String::new(),
            email: String::new(),
            time: 0,
            parents: parents.iter().map(|p| p.to_string()).collect(),
        }
    }

    #[test]
    fn linear_history_single_lane() {
        let commits = vec![c("d", &["c"]), c("c", &["b"]), c("b", &["a"]), c("a", &[])];
        let rows = compute_graph(&commits);
        assert!(rows.iter().all(|r| r.lane == 0));
        assert!(rows[0].before.is_empty() || !rows[0].before[0]);
        assert!(rows.last().unwrap().after.iter().all(|b| !b));
    }

    #[test]
    fn y_merge_uses_second_lane() {
        // a ← b, a ← c, M = b + c
        let commits = vec![
            c("M", &["b", "c"]),
            c("b", &["a"]),
            c("c", &["a"]),
            c("a", &[]),
        ];
        let rows = compute_graph(&commits);
        assert_eq!(rows[0].lane, 0);
        // M satırında iki ebeveyn bağlantısı: b aynı kulvara, c ikinci kulvara.
        assert!(rows[0].edges.contains(&(0, 0)));
        assert!(rows[0].edges.contains(&(0, 1)));
        // c commit'i 1. kulvarda nokta koyar, a'ya eğri iner.
        assert_eq!(rows[2].lane, 1);
        assert!(rows[2].edges.contains(&(1, 0)));
        // a sonrası hiçbir hat sürmez.
        assert!(rows[3].after.iter().all(|b| !b));
    }

    #[test]
    fn octopus_merge() {
        let commits = vec![
            c("M", &["a", "b", "x"]),
            c("a", &[]),
            c("b", &[]),
            c("x", &[]),
        ];
        let rows = compute_graph(&commits);
        // Üç ebeveyn üç farklı kulvara dağılır.
        let targets: std::collections::HashSet<usize> = rows[0].edges.iter().map(|e| e.1).collect();
        assert_eq!(targets.len(), 3);
    }

    #[test]
    fn root_commit_after_merge_closes_lanes() {
        let commits = vec![
            c("m", &["l", "r"]),
            c("l", &["root"]),
            c("r", &["root"]),
            c("root", &[]),
        ];
        let rows = compute_graph(&commits);
        assert!(rows.last().unwrap().after.iter().all(|b| !b));
    }

    #[test]
    fn search_and_file_history() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "Ayşe").unwrap();
        cfg.set_str("user.email", "a@e.st").unwrap();
        let app = crate::AppConfig::default();
        let put = |name: &str, body: &str, msg: &str| {
            std::fs::write(dir.path().join(name), body).unwrap();
            let mut ix = repo.index().unwrap();
            ix.add_path(std::path::Path::new(name)).unwrap();
            ix.write().unwrap();
            crate::commit::commit(&repo, &app, msg).unwrap()
        };
        put("a.txt", "1", "ilk");
        put("b.txt", "1", "Giriş ekranı eklendi");
        let c3 = put("a.txt", "2", "a güncellendi");
        assert_eq!(search(&repo, "giriş", 100, 10).unwrap().len(), 1);
        assert_eq!(search(&repo, "ayşe", 100, 10).unwrap().len(), 3);
        assert_eq!(
            search(&repo, &c3.to_string()[..8], 100, 10).unwrap()[0].oid,
            c3.to_string()
        );
        let fh = file_history(&repo, "a.txt", 100, 10).unwrap();
        assert_eq!(
            fh.iter().map(|c| c.summary.as_str()).collect::<Vec<_>>(),
            ["a güncellendi", "ilk"]
        );
    }
}
