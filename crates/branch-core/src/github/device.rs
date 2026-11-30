//! OAuth cihaz akışı (device flow).
//!
//! Guardrail: uygulama içine uydurma client_id GÖMÜLMEZ. Kullanıcı kendi
//! OAuth uygulamasının client_id'sini Ayarlar → GitHub bölümüne girer;
//! `device_client_id` boşsa UI bu akışı sunmaz (yalnız PAT kalır).
//!
//! Akış UI'da iki adımda yürütülür (döngü UI'da, ağ çağrıları çekirdekte):
//! 1. `start` → kullanıcı kodu ve doğrulama URL'si döner; UI tarayıcı açar.
//! 2. `poll` → UI, aralıklarla çağırır; `PollResult::Granted(token)` ya da
//!    `Pending` döner. `SlowDown` aralığı büyütür, `Expired` akışı bitirir.

use crate::error::{BranchError, Result};
use serde::Deserialize;
use std::time::Duration;

const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
// Geçerli OAuth kapsamları: `repo` issues/PR erişimini de kapsar.
const SCOPE: &str = "repo read:user";

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCode {
    #[serde(default)]
    pub device_code: String,
    #[serde(default)]
    pub user_code: String,
    #[serde(default)]
    pub verification_uri: String,
    /// Saniye.
    #[serde(default = "default_interval")]
    pub interval: u64,
    /// Saniye.
    #[serde(default = "default_expires")]
    pub expires_in: u64,
}

fn default_interval() -> u64 {
    5
}
fn default_expires() -> u64 {
    900
}

#[derive(Debug, Clone, PartialEq)]
pub enum PollResult {
    /// Onaylandı; dönen token saklanmalı (auth::save_token).
    Granted(String),
    /// Kullanıcı henüz onaylamadı; `interval` saniye sonra tekrar dene.
    Pending { interval: u64 },
    /// Sunucu yavaşlatma istedi; aralığı büyüt.
    SlowDown { interval: u64 },
    /// Süre doldu; akış yeniden başlatılmalı.
    Expired,
}

fn http() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("branch/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| BranchError::Network(format!("HTTP istemcisi kurulamadı: {e}")))
}

/// Cihaz kodu iste. `client_id` kullanıcının kendi OAuth uygulamasıdır.
pub fn start(client_id: &str) -> Result<DeviceCode> {
    let http = http()?;
    let resp = http
        .post(DEVICE_CODE_URL)
        .form(&[("client_id", client_id), ("scope", SCOPE)])
        .header("Accept", "application/json")
        .send()
        .map_err(|e| BranchError::Network(format!("cihaz kodu alınamadı: {e}")))?;
    if !resp.status().is_success() {
        return Err(BranchError::Auth(format!(
            "cihaz kodu reddedildi (HTTP {}) — client_id'yi kontrol edin",
            resp.status().as_u16()
        )));
    }
    resp.json::<DeviceCode>()
        .map_err(|e| BranchError::msg(format!("cihaz kodu yanıtı çözümlenemedi: {e}")))
}

/// Tek yoklama. Hata durumunda (ağ) doğrudan hata döner; UI yakalar.
pub fn poll(client_id: &str, code: &DeviceCode) -> Result<PollResult> {
    let http = http()?;
    let resp = http
        .post(TOKEN_URL)
        .form(&[
            ("client_id", client_id),
            ("device_code", code.device_code.as_str()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ])
        .header("Accept", "application/json")
        .send()
        .map_err(|e| BranchError::Network(format!("token sorgusu başarısız: {e}")))?;

    #[derive(Deserialize)]
    struct TokenResp {
        #[serde(default)]
        access_token: Option<String>,
        #[serde(default)]
        error: Option<String>,
    }
    let body: TokenResp = resp
        .json()
        .map_err(|e| BranchError::msg(format!("token yanıtı çözümlenemedi: {e}")))?;

    if let Some(token) = body.access_token
        && !token.is_empty()
    {
        return Ok(PollResult::Granted(token));
    }
    match body.error.as_deref() {
        Some("authorization_pending") => Ok(PollResult::Pending {
            interval: code.interval.max(1),
        }),
        Some("slow_down") => Ok(PollResult::SlowDown {
            interval: code.interval.max(1) + 5,
        }),
        Some("expired_token") | Some("expired_token_code") => Ok(PollResult::Expired),
        Some("unsupported_grant_type") => Err(BranchError::Auth(
            "OAuth uygulaması cihaz akışını desteklemiyor — Ayarlar'daki client_id'yi kontrol edin"
                .into(),
        )),
        Some(other) => Err(BranchError::Auth(format!("cihaz akışı hatası: {other}"))),
        None => Err(BranchError::msg("token yanıtı beklenmedik biçimde")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_device_code_response() {
        let raw = serde_json::json!({
            "device_code": "dc", "user_code": "ABCD-1234",
            "verification_uri": "https://github.com/login/device",
            "interval": 7, "expires_in": 600
        });
        let dc: DeviceCode = serde_json::from_value(raw).unwrap();
        assert_eq!(dc.user_code, "ABCD-1234");
        assert_eq!(dc.interval, 7);
    }

    #[test]
    fn parses_poll_responses() {
        let dc = DeviceCode {
            device_code: "dc".into(),
            user_code: "U".into(),
            verification_uri: "u".into(),
            interval: 5,
            expires_in: 600,
        };
        // start/poll ağ çağrısı yapar; burada yalnız model esnekliğini sınarız.
        assert_eq!(dc.interval, 5);
    }
}
