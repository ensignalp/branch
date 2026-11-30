//! Ortak HTTP istemcisi. Tüm istekler senkron (blocking) çalışır; UI bunları
//! worker thread'lerde çağırır.

use crate::error::{BranchError, Result};
use serde::de::DeserializeOwned;
use std::time::Duration;

pub struct Gh {
    http: reqwest::blocking::Client,
    api_base: String,
    token: String,
}

impl Gh {
    /// `token` doğrulanmış varsayılır (auth::validate sonrası).
    pub fn new(api_base: &str, token: &str) -> Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("branch/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| BranchError::Network(format!("HTTP istemcisi kurulamadı: {e}")))?;
        Ok(Gh {
            http,
            api_base: api_base.trim_end_matches('/').to_string(),
            token: token.to_string(),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.api_base, path)
    }

    fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&serde_json::Value>,
    ) -> Result<reqwest::blocking::Response> {
        let mut req = self
            .http
            .request(method, self.url(path))
            .query(query)
            .bearer_auth(&self.token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(b) = body {
            req = req.json(b);
        }
        req.send().map_err(|e| {
            if e.is_timeout() {
                BranchError::Network(format!("zaman aşımı: {e}"))
            } else if e.is_connect() {
                BranchError::Network(format!("bağlantı kurulamadı: {e}"))
            } else {
                BranchError::Network(format!("ağ hatası: {e}"))
            }
        })
    }

    fn check(resp: reqwest::blocking::Response) -> Result<reqwest::blocking::Response> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        // Hata gövdesinden mesajı çıkar (her zaman JSON değildir).
        let detail = resp
            .json::<serde_json::Value>()
            .ok()
            .and_then(|v| {
                v.get("message")
                    .and_then(|m| m.as_str())
                    .map(|m| m.to_string())
            })
            .unwrap_or_default();
        match status.as_u16() {
            401 => Err(BranchError::Auth(format!(
                "GitHub oturumu geçersiz veya süresi dolmuş{}",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                }
            ))),
            403 => Err(BranchError::Permission(format!(
                "Yetki reddedildi{} — token kapsamını (scope) ve depo izinlerini kontrol edin",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                }
            ))),
            404 => Err(BranchError::Message(format!(
                "bulunamadı{} — depo adını ve özel erişim iznini kontrol edin",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                }
            ))),
            422 => Err(BranchError::Message(format!(
                "istek reddedildi{}",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                }
            ))),
            code if code >= 500 => Err(BranchError::Network(format!(
                "GitHub sunucu hatası ({code})"
            ))),
            code => Err(BranchError::Message(format!("HTTP {code}: {detail}"))),
        }
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let resp = self.send(reqwest::Method::GET, path, query, None)?;
        Self::check(resp)?
            .json::<T>()
            .map_err(|e| BranchError::msg(format!("yanıt çözümlenemedi: {e}")))
    }

    pub fn post<T: DeserializeOwned>(&self, path: &str, body: &serde_json::Value) -> Result<T> {
        let resp = self.send(reqwest::Method::POST, path, &[], Some(body))?;
        Self::check(resp)?
            .json::<T>()
            .map_err(|e| BranchError::msg(format!("yanıt çözümlenemedi: {e}")))
    }

    pub fn patch<T: DeserializeOwned>(&self, path: &str, body: &serde_json::Value) -> Result<T> {
        let resp = self.send(reqwest::Method::PATCH, path, &[], Some(body))?;
        Self::check(resp)?
            .json::<T>()
            .map_err(|e| BranchError::msg(format!("yanıt çözümlenemedi: {e}")))
    }

    pub fn put(&self, path: &str, body: &serde_json::Value) -> Result<()> {
        let resp = self.send(reqwest::Method::PUT, path, &[], Some(body))?;
        Self::check(resp)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_joining_trims_trailing_slash() {
        let gh = Gh::new("https://api.github.com/", "t").unwrap();
        assert_eq!(gh.url("/user"), "https://api.github.com/user");
    }
}
