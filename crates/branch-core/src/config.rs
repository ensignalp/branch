//! Uygulama yapılandırması ve depo kaydı: `~/.config/branch/config.toml`.
//! Kota/Sakaleyn deseni: toleranslı okuma (eksik alan → varsayılan), atomik yazma.

use crate::error::{BranchError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const APP_NAME: &str = "branch";
pub const APP_ID: &str = "com.ensignsoft.Branch";
pub const KEYRING_SERVICE: &str = "com.ensignsoft.Branch";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// "tr" | "en"
    #[serde(default = "default_language")]
    pub language: String,
    /// "system" | "light" | "dark" — ui::theme de okur.
    #[serde(default = "default_appearance")]
    pub appearance: String,
    #[serde(default)]
    pub repos: Vec<RepoEntry>,
    #[serde(default)]
    pub git: GitDefaults,
    #[serde(default)]
    pub github: GithubConfig,
    #[serde(default)]
    pub ui: UiPrefs,
}

/// Arayüz ve davranış tercihleri (Tercihler penceresi). Tüm alanlar
/// varsayılanlı: eski config.toml dosyaları sorunsuz okunur.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    // --- Görünüm ---
    /// "system" | "logo" | "#rrggbb"
    pub accent: String,
    /// "comfortable" | "compact"
    pub density: String,
    /// Yazı ölçeği (0.8 – 1.4).
    pub font_scale: f64,
    /// Diff yazı tipi ailesi.
    pub diff_font: String,
    pub diff_line_numbers: bool,
    pub diff_wrap: bool,
    pub diff_tab_width: u32,
    pub diff_ignore_whitespace: bool,
    /// Yan yana (split) diff.
    pub diff_split: bool,
    /// Pencere köşesi (px, yalnız uygulama başlık çubuğunu çizdiğinde).
    pub window_radius: u32,
    /// Yüzen kartların köşesi (px).
    pub card_radius: u32,
    /// "auto" | "app" | "desktop" — başlık çubuğunu kim çizer (yeniden başlatınca).
    pub titlebar: String,
    /// Pencere boyutu (Shift gibi hatırlanır).
    pub window_width: i32,
    pub window_height: i32,
    pub window_maximized: bool,
    // --- Yerleşim ---
    pub sidebar_width: i32,
    pub sidebar_collapsed: bool,
    /// Değişiklikler: klasör ağacı (false = düz liste).
    pub changes_tree: bool,
    // --- Genel ---
    pub open_last_repo: bool,
    pub last_repo: Option<String>,
    /// 0 = kapalı.
    pub auto_fetch_minutes: u32,
    pub refresh_on_focus: bool,
    pub notifications: bool,
    // --- Gelişmiş ---
    /// "auto" | "on" | "off"
    pub watcher: String,
    /// Bu sayıdan fazla değişiklikte +/- satır sayıları hesaplanmaz.
    pub count_limit: usize,
    /// Bu satırdan büyük diff'ler önce kısaltılmış gösterilir.
    pub big_diff_lines: usize,
    /// Dosya izleyicinin izleyeceği en fazla klasör sayısı.
    pub watch_dir_limit: usize,
}

impl Default for UiPrefs {
    fn default() -> Self {
        UiPrefs {
            accent: "system".into(),
            density: "comfortable".into(),
            font_scale: 1.0,
            diff_font: "monospace".into(),
            diff_line_numbers: true,
            diff_wrap: false,
            diff_tab_width: 4,
            diff_ignore_whitespace: false,
            diff_split: false,
            window_radius: 18,
            card_radius: 15,
            titlebar: "auto".into(),
            window_width: 1360,
            window_height: 860,
            window_maximized: false,
            sidebar_width: 240,
            sidebar_collapsed: false,
            changes_tree: true,
            open_last_repo: true,
            last_repo: None,
            auto_fetch_minutes: 0,
            refresh_on_focus: true,
            notifications: true,
            watcher: "auto".into(),
            count_limit: 1500,
            big_diff_lines: 4000,
            watch_dir_limit: 6000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoEntry {
    pub name: String,
    pub path: String,
}

/// Depoda user.name/email yoksa commit imzası için uygulama düzeyinde yedek.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitDefaults {
    #[serde(default)]
    pub user_name: Option<String>,
    #[serde(default)]
    pub user_email: Option<String>,
    /// Yeni depoların ilk dal adı.
    #[serde(default = "default_branch_name")]
    pub default_branch: String,
    /// "merge" | "ff-only"
    #[serde(default = "default_pull_strategy")]
    pub pull_strategy: String,
    /// Dal birleştirmede varsayılan --no-ff.
    #[serde(default)]
    pub no_ff_default: bool,
    /// Zorla itmede uzak ucun son getirilen hâliyle aynı olduğunu doğrula.
    #[serde(default = "yes")]
    pub force_with_lease: bool,
    /// Boş commit kutusuna konan şablon.
    #[serde(default)]
    pub commit_template: String,
    /// Commit özeti için uyarı sınırı (0 = kapalı).
    #[serde(default = "default_summary_limit")]
    pub summary_limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubConfig {
    /// GitHub Enterprise için üzerine yazılabilir.
    #[serde(default = "default_api_base")]
    pub api_base: String,
    #[serde(default = "default_web_base")]
    pub web_base: String,
    /// OAuth cihaz akışı için KENDİ OAuth uygulamanızın client_id'si.
    /// Boşsa UI yalnızca PAT ile giriş sunar (uydurma client_id gömülmez).
    #[serde(default)]
    pub device_client_id: Option<String>,
    /// Girişli kullanıcı (PAT doğrulandığında yazılır; yalnızca login adı).
    #[serde(default)]
    pub username: Option<String>,
    /// Yayınla diyaloğunda "özel depo" varsayılanı.
    #[serde(default = "yes")]
    pub default_private: bool,
    /// Yeni PR'lar taslak olarak açılsın mı.
    #[serde(default)]
    pub pr_draft_default: bool,
}

fn default_language() -> String {
    "tr".into()
}
fn default_appearance() -> String {
    "system".into()
}
fn default_branch_name() -> String {
    "main".into()
}
fn default_pull_strategy() -> String {
    "merge".into()
}
fn default_summary_limit() -> usize {
    72
}
fn yes() -> bool {
    true
}
fn default_api_base() -> String {
    "https://api.github.com".into()
}
fn default_web_base() -> String {
    "https://github.com".into()
}

impl Default for AppConfig {
    fn default() -> Self {
        serde_json::from_str("{}").unwrap()
    }
}

impl Default for GitDefaults {
    fn default() -> Self {
        serde_json::from_str("{}").unwrap()
    }
}

impl Default for GithubConfig {
    fn default() -> Self {
        serde_json::from_str("{}").unwrap()
    }
}

impl AppConfig {
    pub fn config_dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(APP_NAME)
    }

    /// Anahtarlık yoksa PAT'in 0600 izinle saklandığı yedek dosya.
    pub fn token_fallback_file() -> PathBuf {
        Self::config_dir().join("github-token")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::config_dir())
    }

    /// Bozuk/eksik dosya panik üretmez; varsayılanlarla açılır.
    pub fn load_from(dir: &Path) -> Self {
        let path = dir.join("config.toml");
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        toml::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::config_dir())
    }

    pub fn save_to(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir).map_err(BranchError::Io)?;
        let text = toml::to_string_pretty(self)
            .map_err(|e| BranchError::Message(format!("config serialize: {e}")))?;
        let path = dir.join("config.toml");
        let tmp = dir.join("config.toml.tmp");
        std::fs::write(&tmp, text).map_err(BranchError::Io)?;
        std::fs::rename(&tmp, &path).map_err(BranchError::Io)?;
        Ok(())
    }

    pub fn add_repo(&mut self, name: impl Into<String>, path: impl Into<String>) {
        let path = path.into();
        self.repos.retain(|r| r.path != path);
        self.repos.insert(
            0,
            RepoEntry {
                name: name.into(),
                path,
            },
        );
    }

    pub fn remove_repo(&mut self, path: &str) {
        self.repos.retain(|r| r.path != path);
    }
}

/// Uygulama veri dizini: `~/.local/share/branch`
/// (sanal dal durumları, işlem günlüğü, geçici yedekler).
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_NAME)
}

pub fn lanes_dir() -> PathBuf {
    data_dir().join("lanes")
}

pub fn ops_dir() -> PathBuf {
    data_dir().join("ops")
}

/// Çökme günlüğü dizini: `~/.local/state/branch`.
pub fn state_dir() -> PathBuf {
    dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_NAME)
}

pub fn tmp_dir() -> PathBuf {
    data_dir().join("tmp")
}

/// Depo yolundan kararlı dosya anahtarı (günlük/kulvar dosyaları için).
pub fn repo_key(path: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in path.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = AppConfig::load_from(dir.path());
        assert_eq!(cfg.language, "tr");
        assert!(cfg.repos.is_empty());

        let mut cfg = cfg;
        cfg.add_repo("deneme", "/tmp/deneme");
        cfg.github.username = Some("kullanici".into());
        cfg.save_to(dir.path()).unwrap();

        let cfg2 = AppConfig::load_from(dir.path());
        assert_eq!(cfg2.repos.len(), 1);
        assert_eq!(cfg2.repos[0].name, "deneme");
        assert_eq!(cfg2.github.username.as_deref(), Some("kullanici"));
    }

    #[test]
    fn broken_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), "{{{ bozuk").unwrap();
        assert!(AppConfig::load_from(dir.path()).repos.is_empty());
    }

    #[test]
    fn repo_key_stable() {
        assert_eq!(repo_key("/a/b"), repo_key("/a/b"));
        assert_ne!(repo_key("/a/b"), repo_key("/a/c"));
    }

    #[test]
    fn old_config_gets_new_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("config.toml"),
            "appearance = \"dark\"\n[git]\nuser_name = \"x\"\n[ui]\ndensity = \"compact\"\n",
        )
        .unwrap();
        let cfg = AppConfig::load_from(dir.path());
        assert_eq!(cfg.appearance, "dark");
        assert_eq!(cfg.git.user_name.as_deref(), Some("x"));
        assert_eq!(cfg.git.default_branch, "main");
        assert!(cfg.git.force_with_lease);
        assert_eq!(cfg.ui.density, "compact");
        assert_eq!(cfg.ui.accent, "system");
        assert_eq!(cfg.ui.sidebar_width, 240);
        assert_eq!((cfg.ui.window_radius, cfg.ui.card_radius), (18, 15));
        assert!(cfg.github.default_private);
    }
}
