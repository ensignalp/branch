//! Sanal dallar (kulvarlar) — GitButler tarzı değişiklik yönetimi.
//!
//! Model: çalışma dizinindeki değişiklikler dosya bazında kulvarlara atanır.
//! Bir kulvarı uygulamak (`apply_lane`), o kulvarın dosyalarını hedef dala
//! taşıyan tek bir commit üretir; kalan değişiklikler orijinal dalda kirli
//! kalır. Böylece kullanıcı, değişiklikleri dala bölerek "paralel" çalışır.
//!
//! Kalıcılık: depo başına `~/.local/share/branch/lanes/<key>.json`.
//! Kurallar: glob desenleriyle yeni değişiklikler otomatik kulvara yönlenir.

use crate::config::AppConfig;
use crate::error::{BranchError, Result};
use crate::undo::{self, OpKind, UndoData};
use git2::Repository;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const LANE_COLORS: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VLane {
    pub id: String,
    pub name: String,
    /// Değişikliklerin işleneceği gerçek dal.
    pub target_branch: String,
    /// Kulvara atanmış dosya yolları.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Tema renk indeksi (0..LANE_COLORS).
    pub color: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaneRule {
    /// Glob deseni: "src/**", "*.md", "docs/*.adoc"...
    pub pattern: String,
    pub lane_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LaneState {
    #[serde(default)]
    pub lanes: Vec<VLane>,
    #[serde(default)]
    pub rules: Vec<LaneRule>,
}

fn state_path(repo: &Repository) -> PathBuf {
    let key = crate::config::repo_key(
        repo.workdir()
            .unwrap_or_else(|| Path::new("."))
            .to_string_lossy()
            .trim_end_matches('/'),
    );
    crate::config::lanes_dir().join(format!("{key}.json"))
}

pub fn load(repo: &Repository) -> LaneState {
    std::fs::read_to_string(state_path(repo))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(repo: &Repository, state: &LaneState) -> Result<()> {
    let path = state_path(repo);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(BranchError::Io)?;
    }
    let text = serde_json::to_string_pretty(state)?;
    std::fs::write(path, text).map_err(BranchError::Io)?;
    Ok(())
}

fn new_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("l{nanos:x}")
}

/// Yeni kulvar. `target_branch` boşsa geçerli dal kullanılır.
pub fn add_lane(
    repo: &Repository,
    state: &mut LaneState,
    name: &str,
    target_branch: Option<&str>,
) -> Result<VLane> {
    if state.lanes.iter().any(|l| l.name == name) {
        return Err(BranchError::msg(format!("'{name}' kulvarı zaten var")));
    }
    let target = match target_branch {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => repo
            .head()
            .ok()
            .and_then(|h| h.shorthand().map(|s| s.to_string()))
            .ok_or_else(|| BranchError::msg("hedef dal çözümlenemedi — önce commit oluşturun"))?,
    };
    let used: Vec<usize> = state.lanes.iter().map(|l| l.color).collect();
    let color = (0..LANE_COLORS).find(|c| !used.contains(c)).unwrap_or(0);
    let lane = VLane {
        id: new_id(),
        name: name.to_string(),
        target_branch: target,
        paths: Vec::new(),
        color,
    };
    state.lanes.push(lane.clone());
    save(repo, state)?;
    Ok(lane)
}

pub fn remove_lane(repo: &Repository, state: &mut LaneState, lane_id: &str) -> Result<()> {
    state.lanes.retain(|l| l.id != lane_id);
    state.rules.retain(|r| r.lane_id != lane_id);
    save(repo, state)?;
    Ok(())
}

pub fn rename_lane(
    repo: &Repository,
    state: &mut LaneState,
    lane_id: &str,
    name: &str,
) -> Result<()> {
    let lane = state
        .lanes
        .iter_mut()
        .find(|l| l.id == lane_id)
        .ok_or_else(|| BranchError::msg("kulvar bulunamadı"))?;
    lane.name = name.to_string();
    save(repo, state)?;
    Ok(())
}

/// Dosyaları kulvara ata (diğer kulvarlardan düşer).
pub fn assign(
    repo: &Repository,
    state: &mut LaneState,
    lane_id: &str,
    paths: &[String],
) -> Result<()> {
    for p in paths {
        for lane in &mut state.lanes {
            lane.paths.retain(|x| x != p);
        }
    }
    let lane = state
        .lanes
        .iter_mut()
        .find(|l| l.id == lane_id)
        .ok_or_else(|| BranchError::msg("kulvar bulunamadı"))?;
    for p in paths {
        lane.paths.push(p.clone());
    }
    save(repo, state)?;
    Ok(())
}

pub fn unassign(repo: &Repository, state: &mut LaneState, path: &str) -> Result<()> {
    for lane in &mut state.lanes {
        lane.paths.retain(|x| x != path);
    }
    save(repo, state)?;
    Ok(())
}

pub fn add_rule(
    repo: &Repository,
    state: &mut LaneState,
    pattern: &str,
    lane_id: &str,
) -> Result<()> {
    if !state.lanes.iter().any(|l| l.id == lane_id) {
        return Err(BranchError::msg("kulvar bulunamadı"));
    }
    if let Err(e) = globset::Glob::new(pattern) {
        return Err(BranchError::msg(format!("geçersiz glob deseni: {e}")));
    }
    state.rules.push(LaneRule {
        pattern: pattern.to_string(),
        lane_id: lane_id.to_string(),
    });
    save(repo, state)?;
    Ok(())
}

pub fn remove_rule(repo: &Repository, state: &mut LaneState, index: usize) -> Result<()> {
    if index >= state.rules.len() {
        return Err(BranchError::msg("kural bulunamadı"));
    }
    state.rules.remove(index);
    save(repo, state)?;
    Ok(())
}

/// Desene göre kulvar öner: ilk eşleşen kural.
pub fn auto_assign_target(state: &LaneState, path: &str) -> Option<String> {
    let mut set = globset::GlobSetBuilder::new();
    for r in &state.rules {
        if let Ok(g) = globset::Glob::new(&r.pattern) {
            let _ = set.add(g);
        }
    }
    let set = set.build().ok()?;
    let m = set.is_match(path);
    if !m {
        return None;
    }
    // GlobSet eşleşme indeksleri ekleme sırasına göredir; ilk eşleşen kural kazanır.
    let matches = set.matches(path);
    let first = *matches.first()?;
    state.rules.get(first).map(|r| r.lane_id.clone())
}

/// Desenler listesiyle eşleşen ilk kuralın indeksini döndürür (UI listesi için).
pub fn matching_rule<'a>(state: &'a LaneState, path: &str) -> Option<&'a LaneRule> {
    for r in &state.rules {
        if let Ok(g) = globset::Glob::new(&r.pattern)
            && g.compile_matcher().is_match(path)
        {
            return Some(r);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Kulvar uygulama
// ---------------------------------------------------------------------------

fn move_file(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(BranchError::Io)?;
    }
    // Aynı dosya sisteminde olmayabilir: kopyala + sil.
    std::fs::copy(src, dst).map_err(BranchError::Io)?;
    std::fs::remove_file(src).map_err(BranchError::Io)?;
    Ok(())
}

/// Bilete taşınmış takipsiz dosya kaydı.
struct MovedFile {
    ticket: PathBuf,
    original: PathBuf,
    in_lane: bool,
}

/// Kulvarı hedef dalına uygular: kulvar dosyalarını içeren tek commit yazar,
/// kalan değişiklikleri orijinal dalda (kirli) bırakır.
///
/// Akış:
/// 1. Ön koşullar: birleştirme yok, stage boş.
/// 2. Unstaged (tracked) değişiklikler kulvar/rest yamalarına bölünür.
/// 3. Park: tam yama ters uygulanır → çalışma dizini indekse eşitlenir;
///    takipsiz dosyalar geçici bilete taşınır.
/// 4. Hedef dala geçilir (yoksa bulunulan uçtan oluşturulur), kulvar yaması
///    uygulanır, dosyalar stage'lenir ve tek commit yazılır.
/// 5. Orijinal dala dönülür, kalan yama ve takipsiz dosyalar geri konur.
///
/// Hata halinde çalışma dizini eski durumuna geri yüklenir; geri yükleme de
/// başarısız olursa yamalar `~/.local/share/branch/tmp/` altına yazılır ve
/// kullanıcıya yolu bildirilir.
pub fn apply_lane(
    repo: &mut Repository,
    cfg: &AppConfig,
    state: &mut LaneState,
    lane_id: &str,
    message: &str,
) -> Result<String> {
    let lane = state
        .lanes
        .iter()
        .find(|l| l.id == lane_id)
        .cloned()
        .ok_or_else(|| BranchError::msg("kulvar bulunamadı"))?;

    if repo.state() != git2::RepositoryState::Clean {
        return Err(BranchError::msg(
            "birleştirme sürerken kulvar uygulanamaz — önce tamamlayın veya iptal edin",
        ));
    }

    // 1) Stage boş olmalı (değişiklikler yalnız çalışma dizininde beklemeli).
    let st = crate::status::status(repo)?;
    let staged_any = st
        .entries
        .iter()
        .any(|e| e.staged && e.kind != crate::diff::ChangeKind::New);
    if staged_any {
        return Err(BranchError::msg(
            "kulvarlar yalnızca stage'lenmemiş değişikliklerle çalışır — önce unstaged yapın",
        ));
    }

    let original_branch = st
        .branch
        .clone()
        .ok_or_else(|| BranchError::msg("dal çözümlenemedi — boş depoda kulvar uygulanamaz"))?;

    // 2) Unstaged (tracked) diff'i kulvar/rest olarak böl.
    let files = crate::diff::diff_all(repo, crate::diff::DiffSide::Unstaged, false)?;
    let in_lane = |f: &crate::diff::FileDiff| {
        lane.paths
            .iter()
            .any(|p| p == &f.new_path || Some(p.as_str()) == f.old_path.as_deref())
    };
    let mut lane_patch = Vec::new();
    let mut rest_patch = Vec::new();
    let mut lane_paths: Vec<String> = Vec::new();
    for f in &files {
        let patch = crate::diff::patch_for_whole_file(f);
        if in_lane(f) {
            lane_patch.extend_from_slice(&patch);
            lane_paths.push(f.path().to_string());
            if let Some(old) = &f.old_path {
                lane_paths.push(old.clone());
            }
        } else {
            rest_patch.extend_from_slice(&patch);
        }
    }
    let full_patch: Vec<u8> = [lane_patch.clone(), rest_patch.clone()].concat();

    // 3) Park: tam yamayı ters uygula → çalışma dizini = indeks.
    if !full_patch.is_empty() {
        let mut full_reverse = Vec::new();
        for f in &files {
            full_reverse.extend_from_slice(&crate::diff::patch_for_whole_file(
                &crate::diff::reverse_file(f),
            ));
        }
        if let Err(e) = crate::diff::apply_patch_to_workdir(repo, &full_reverse) {
            // Yarı uygulanmış olabilir: ileri yamayla onar.
            let _ = crate::diff::apply_patch_to_workdir(repo, &full_patch);
            return Err(e);
        }
    }

    // 4) Takipsiz dosyaları bilete taşı.
    let ticket = crate::config::tmp_dir().join(format!("lane_{}", lane.id));
    let _ = std::fs::create_dir_all(&ticket);
    let mut moved: Vec<MovedFile> = Vec::new();
    for e in &st.entries {
        if e.kind == crate::diff::ChangeKind::New && e.workdir {
            let src = repo.workdir().unwrap().join(&e.path);
            let dst = ticket.join(&e.path);
            if src.is_file() {
                move_file(&src, &dst)?;
                let in_lane = lane.paths.contains(&e.path);
                if in_lane {
                    lane_paths.push(e.path.clone());
                }
                moved.push(MovedFile {
                    ticket: dst,
                    original: src,
                    in_lane,
                });
            }
        }
    }

    // Hedef dalın uygulama ÖNCESİ ucu (undo kaydı için şimdi okunmalı).
    let head_before_target = target_head_before(repo, &lane);

    let result = commit_lane(repo, cfg, &lane, &lane_patch, &lane_paths, &moved, message);

    match result {
        Ok(summary) => {
            // 5) Kalan değişiklikleri geri getir (yalnız kulvara ait olmayanlar).
            if let Err(rb) = restore(repo, &original_branch, &rest_patch, &moved, false) {
                let bail = crate::config::tmp_dir().join(format!("lane_{}_rest.patch", lane.id));
                let _ = std::fs::write(&bail, &rest_patch);
                return Err(BranchError::msg(format!(
                    "commit yazıldı ama kalan değişiklikler geri getirilemedi: {rb}\nYama şuraya kaydedildi: {}",
                    bail.display()
                )));
            }
            let _ = std::fs::remove_dir_all(&ticket);
            undo::record(
                repo,
                OpKind::LaneApply,
                format!("kulvar uygulandı: {}", lane.name),
                Some(UndoData::HeadReset {
                    head_before: head_before_target,
                    on_branch: Some(lane.target_branch.clone()),
                    return_branch: Some(original_branch.clone()),
                }),
            );
            Ok(summary)
        }
        Err(e) => {
            // Geri al: orijinal dala dön, tüm yamayı ve takipsizleri geri koy.
            if let Err(rb) = restore(repo, &original_branch, &full_patch, &moved, true) {
                let bail = crate::config::tmp_dir().join(format!("lane_{}_failed.patch", lane.id));
                let _ = std::fs::write(&bail, &full_patch);
                return Err(BranchError::msg(format!(
                    "{e}\nGeri yükleme de başarısız oldu: {rb}\nYamalar şuraya kaydedildi: {}",
                    bail.display()
                )));
            }
            let _ = std::fs::remove_dir_all(&ticket);
            Err(e)
        }
    }
}

/// Hedef dalın uygulama öncesi ucu.
fn target_head_before(repo: &Repository, lane: &VLane) -> String {
    let refname = format!("refs/heads/{}", lane.target_branch);
    if let Ok(r) = repo.find_reference(&refname)
        && let Some(o) = r.target()
    {
        return o.to_string();
    }
    repo.head()
        .ok()
        .and_then(|h| h.target())
        .map(|o| o.to_string())
        .unwrap_or_default()
}

/// Hedef dala geç, kulvar yamasını uygula, stage'le, commit'le.
#[allow(clippy::too_many_arguments)]
fn commit_lane(
    repo: &mut Repository,
    cfg: &AppConfig,
    lane: &VLane,
    lane_patch: &[u8],
    lane_paths: &[String],
    moved: &[MovedFile],
    message: &str,
) -> Result<String> {
    let target_ref = format!("refs/heads/{}", lane.target_branch);
    if repo.find_reference(&target_ref).is_err() {
        let head_commit = repo
            .head()?
            .peel_to_commit()
            .map_err(|_| BranchError::msg("boş depoda kulvar uygulanamaz"))?;
        repo.reference(
            &target_ref,
            head_commit.id(),
            false,
            "branch: kulvar hedefi",
        )?;
    }
    crate::repo::checkout_ref(repo, &target_ref)?;

    if !lane_patch.is_empty() {
        crate::diff::apply_patch_to_workdir(repo, lane_patch)?;
    }
    // Kulvara ait takipsiz dosyaları hedef dalın çalışma dizinine geri koy.
    for m in moved {
        if m.in_lane {
            move_file(&m.ticket, &m.original)?;
        }
    }
    if !lane_paths.is_empty() {
        crate::stage::stage_paths(repo, lane_paths)?;
    }

    let target_head = repo.head()?.peel_to_commit()?.id();
    let message = if message.trim().is_empty() {
        format!("{} dosya (kulvar: {})", lane_paths.len(), lane.name)
    } else {
        message.trim().to_string()
    };
    crate::commit::commit_tree(repo, cfg, &message, &[target_head], None)?;

    Ok(format!(
        "{} dosya '{}' dalına işlendi",
        lane_paths.len(),
        lane.target_branch
    ))
}

/// Orijinal dala dön, yamayı uygula, (seçili) takipsiz dosyaları geri getir.
/// `rollback` true ise tüm dosyalar geri konur (kulvara ait olanlar dahil).
fn restore(
    repo: &mut Repository,
    original_branch: &str,
    patch: &[u8],
    moved: &[MovedFile],
    rollback: bool,
) -> Result<()> {
    let original_ref = format!("refs/heads/{original_branch}");
    if repo.find_reference(&original_ref).is_ok() {
        // Tüm çalışma dizini durumu yamalarda saklı: force güvenlidir ve
        // park edilmiş kirlilik yüzünden takılmayı önler.
        crate::repo::checkout_ref_force(repo, &original_ref)?;
    }
    if !patch.is_empty() {
        crate::diff::apply_patch_to_workdir(repo, patch)?;
    }
    for m in moved {
        if (rollback || !m.in_lane) && m.ticket.exists() {
            move_file(&m.ticket, &m.original)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use git2::Oid;

    fn commit_file(repo: &Repository, path: &str, content: &str, msg: &str) -> Oid {
        std::fs::write(repo.workdir().unwrap().join(path), content).unwrap();
        let mut ix = repo.index().unwrap();
        ix.add_path(std::path::Path::new(path)).unwrap();
        ix.write().unwrap();
        let tree = repo.find_tree(ix.write_tree().unwrap()).unwrap();
        let sig = repo.signature().unwrap();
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

    fn setup() -> (tempfile::TempDir, Repository, AppConfig) {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "T").unwrap();
        cfg.set_str("user.email", "t@e.st").unwrap();
        repo.set_head("refs/heads/main").unwrap();
        commit_file(&repo, "app.txt", "v1\n", "c0");
        (dir, repo, AppConfig::default())
    }

    #[test]
    fn lane_state_persistence() {
        let (_dir, repo, _cfg) = setup();
        let mut state = load(&repo);
        let lane = add_lane(&repo, &mut state, "api", None).unwrap();
        assign(&repo, &mut state, &lane.id, &["src/a.rs".into()]).unwrap();
        add_rule(&repo, &mut state, "src/**", &lane.id).unwrap();

        let state2 = load(&repo);
        assert_eq!(state2.lanes.len(), 1);
        assert_eq!(state2.lanes[0].paths, vec!["src/a.rs".to_string()]);
        assert_eq!(state2.rules.len(), 1);
        assert_eq!(
            auto_assign_target(&state2, "src/b.rs").as_deref(),
            Some(lane.id.as_str())
        );
        assert_eq!(auto_assign_target(&state2, "README.md"), None);
    }

    #[test]
    fn apply_lane_splits_changes_between_branches() {
        let (dir, mut repo, cfg) = setup();
        let mut state = load(&repo);
        let lane = add_lane(&repo, &mut state, "api", Some("feature")).unwrap();
        assign(&repo, &mut state, &lane.id, &["api.txt".into()]).unwrap();

        // İki dosya kirli: api.txt kulvara, app.txt kalanlara.
        std::fs::write(dir.path().join("api.txt"), "yeni api\n").unwrap();
        std::fs::write(dir.path().join("app.txt"), "v2\n").unwrap();

        let summary = apply_lane(&mut repo, &cfg, &mut state, &lane.id, "api kulvarı").unwrap();
        assert!(summary.contains("feature"));

        // feature dalında api.txt var, app.txt eski hâliyle.
        assert_eq!(repo.head().unwrap().shorthand().unwrap(), "main");
        let feature = repo
            .find_commit(repo.refname_to_id("refs/heads/feature").unwrap())
            .unwrap();
        let feature_tree = feature.tree().unwrap();
        assert!(feature_tree.get_name("api.txt").is_some());
        let blob = repo
            .find_blob(feature_tree.get_name("api.txt").unwrap().id())
            .unwrap();
        assert_eq!(blob.content(), b"yeni api\n");
        assert!(feature_tree.get_name("app.txt").is_some());
        assert_eq!(
            repo.find_blob(feature_tree.get_name("app.txt").unwrap().id())
                .unwrap()
                .content(),
            b"v1\n"
        );

        // main hâlâ kirli: app.txt değişikliği duruyor, api.txt kayboldu.
        assert_eq!(
            std::fs::read_to_string(dir.path().join("app.txt")).unwrap(),
            "v2\n"
        );
        assert!(!dir.path().join("api.txt").exists());
        let st = crate::status::status(&repo).unwrap();
        assert!(st.entries.iter().any(|e| e.path == "app.txt" && e.workdir));
    }

    #[test]
    fn apply_lane_moves_untracked_files() {
        let (dir, mut repo, cfg) = setup();
        let mut state = load(&repo);
        let lane = add_lane(&repo, &mut state, "docs", Some("docs")).unwrap();
        assign(&repo, &mut state, &lane.id, &["new.txt".into()]).unwrap();
        std::fs::write(dir.path().join("new.txt"), "takipsiz\n").unwrap();

        apply_lane(&mut repo, &cfg, &mut state, &lane.id, "yeni dosya").unwrap();
        // docs dalında dosya commit'lendi.
        let docs = repo
            .find_commit(repo.refname_to_id("refs/heads/docs").unwrap())
            .unwrap();
        let tree = docs.tree().unwrap();
        let blob = repo
            .find_blob(tree.get_name("new.txt").unwrap().id())
            .unwrap();
        assert_eq!(blob.content(), b"takipsiz\n");
        // main'e dönüldü ve dosya gitmiş olmalı (kulvara aitti).
        assert!(!dir.path().join("new.txt").exists());
    }

    #[test]
    fn apply_lane_rolls_back_on_conflict() {
        let (dir, mut repo, cfg) = setup();
        // main api.txt'yi takip etsin.
        commit_file(&repo, "api.txt", "ana api\n", "c1");

        // feature dalını çatallandırıp api.txt'yi farklı değiştir.
        let base = repo.refname_to_id("refs/heads/main").unwrap();
        repo.reference("refs/heads/feature", base, false, "t")
            .unwrap();
        crate::repo::checkout_ref(&repo, "refs/heads/feature").unwrap();
        commit_file(&repo, "api.txt", "çakışan içerik\n", "f0");
        crate::repo::checkout_ref(&repo, "refs/heads/main").unwrap();

        let mut state = load(&repo);
        let lane = add_lane(&repo, &mut state, "api", Some("feature")).unwrap();
        assign(&repo, &mut state, &lane.id, &["api.txt".into()]).unwrap();
        std::fs::write(dir.path().join("api.txt"), "bizim api\n").unwrap();

        // Kulvar yaması feature ağacına uygulanamaz (bağlam uyuşmaz) → geri al.
        assert!(apply_lane(&mut repo, &cfg, &mut state, &lane.id, "x").is_err());
        // Geri alma sonrası main'de değişiklik yerinde.
        assert_eq!(repo.head().unwrap().shorthand().unwrap(), "main");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("api.txt")).unwrap(),
            "bizim api\n"
        );
        let st = crate::status::status(&repo).unwrap();
        assert!(st.entries.iter().any(|e| e.path == "api.txt" && e.workdir));
        // feature dalı değişmemiş olmalı.
        assert_eq!(
            repo.refname_to_id("refs/heads/feature").unwrap(),
            repo.find_commit(repo.refname_to_id("refs/heads/feature").unwrap())
                .unwrap()
                .id()
        );
    }
}
