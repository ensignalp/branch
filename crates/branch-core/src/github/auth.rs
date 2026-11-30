//! GitHub kimlik doğrulaması: PAT saklama ve doğrulama.
//!
//! Saklama stratejisi (kota/sakaleyn deseni):
//! 1. Birincil: sistem anahtarlığı (GNOME Keyring / KWallet) üzerinden
//!    `keyring` kasası — service `com.ensignsoft.Branch`, account `github`.
//! 2. Yedek: anahtarlık yoksa `~/.config/branch/github-token` dosyası,
//!    0600 izinleriyle. Bu yedek "güvensiz bayrağı" sayılır; UI kullanıcıyı
//!    uyarır.
//!
//! Token değeri asla loglanmaz, hatada yazdırılmaz.

use crate::config::{AppConfig, KEYRING_SERVICE};
use crate::error::{BranchError, Result};
use crate::github::client::Gh;
use crate::github::models::GhUser;

const KEYRING_ACCOUNT: &str = "github";

fn entry() -> Result<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .map_err(|e| BranchError::Keyring(format!("anahtarlık erişilemedi: {e}")))
}

/// Anahtarlıkta saklanan PAT; yoksa 0600 yedek dosyaya bakar.
/// Dönen hata `kind() == Auth` değildir (bulunamama normal bir durumdur);
/// çağıranlar `is_ok()` ile kontrol eder.
pub fn stored_token() -> std::result::Result<String, BranchError> {
    match entry().and_then(|e| {
        e.get_password()
            .map_err(|e| BranchError::Keyring(format!("anahtarlık okunamadı: {e}")))
    }) {
        Ok(t) if !t.is_empty() => return Ok(t),
        _ => {}
    }
    // Yedek dosya.
    let path = AppConfig::token_fallback_file();
    let text = std::fs::read_to_string(&path).map_err(|_| {
        BranchError::Auth("GitHub token bulunamadı — Ayarlar → GitHub'dan giriş yapın".into())
    })?;
    let token = text.trim().to_string();
    if token.is_empty() {
        return Err(BranchError::Auth(
            "GitHub token boş — yeniden giriş yapın".into(),
        ));
    }
    Ok(token)
}

/// PAT var mı? (sync.rs işlem öncesi denetimi)
pub fn has_token() -> bool {
    stored_token().is_ok()
}

/// PAT'i anahtarlığa yazar; anahtarlık çalışmıyorsa 0600 yedek dosyaya yazar.
/// Dönen `insecure` true ise yedek dosya kullanıldı (UI uyarı gösterir).
pub fn save_token(token: &str) -> Result<bool> {
    let token = token.trim();
    if token.is_empty() {
        return Err(BranchError::msg("token boş olamaz"));
    }
    match entry().and_then(|e| {
        e.set_password(token)
            .map_err(|e| BranchError::Keyring(format!("anahtarlığa yazılamadı: {e}")))
    }) {
        Ok(()) => {
            // Yedek dosyada eski token kalmış olabilir; temizle.
            let _ = std::fs::remove_file(AppConfig::token_fallback_file());
            Ok(false)
        }
        Err(_) => {
            let path = AppConfig::token_fallback_file();
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(BranchError::Io)?;
            }
            std::fs::write(&path, format!("{token}\n")).map_err(BranchError::Io)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
            Ok(true)
        }
    }
}

/// Saklanan tokeni tamamen siler (çıkış).
pub fn delete_token() -> Result<()> {
    if let Ok(e) = entry() {
        // Silinmiş olması normaldir (NoEntry).
        let _ = e.delete_credential();
    }
    let _ = std::fs::remove_file(AppConfig::token_fallback_file());
    Ok(())
}

/// Tokeni GET /user ile doğrular; kullanıcı bilgisini döndürür.
/// 401 → Auth hatası (UI yeni token ister).
pub fn validate(api_base: &str, token: &str) -> Result<GhUser> {
    let gh = Gh::new(api_base, token)?;
    gh.get("/user", &[])
}

/// Uygulama genelinde kullanıma hazır istemci: token config'den değil
/// anahtarlıktan okunur ve doğrulanmış varsayılır.
pub fn client(cfg: &AppConfig) -> Result<Gh> {
    let token = stored_token()?;
    Gh::new(&cfg.github.api_base, &token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_token_rejected() {
        assert!(save_token("   ").is_err());
    }

    #[test]
    fn stored_token_reports_missing_cleanly() {
        // Test ortamında anahtarlık muhtemelen token yok; yedek dosya da yok.
        // Bu bir hata değildir — Auth mesajı dönmeli.
        if !has_token() {
            let err = stored_token().unwrap_err();
            assert_eq!(err.kind(), crate::error::ErrorKind::Auth);
        }
    }
}
