//! Hata sınıflandırması. Çekirdek teknik mesajları İngilizce üretir; kullanıcıya
//! dönük başlıklar ve öneriler UI tarafındaki i18n katmanında `ErrorKind`
//! üzerinden seçilir.

#[derive(Debug, thiserror::Error)]
pub enum BranchError {
    #[error("{0}")]
    Git(#[from] git2::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("network: {0}")]
    Network(String),
    #[error("auth: {0}")]
    Auth(String),
    #[error("permission denied: {0}")]
    Permission(String),
    #[error("merge conflict: {paths:?}")]
    Conflict { paths: Vec<String> },
    #[error("not a git repository: {0}")]
    NotRepository(String),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("toml: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("keyring: {0}")]
    Keyring(String),
    #[error("{0}")]
    Message(String),
}

/// UI'ın diyalog türünü seçerken kullandığı kaba sınıf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Token yok / geçersiz / süresi dolmuş → kimlik doğrulama diyaloğu.
    Auth,
    /// Birleştirme çakışması → çözüm aracı.
    Conflict,
    /// Ağ kesintisi → yeniden dene.
    Network,
    /// Yetki reddi (403/404, push reddi) → açıklama.
    Permission,
    NotRepository,
    Other,
}

impl BranchError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            BranchError::Auth(_) => ErrorKind::Auth,
            BranchError::Conflict { .. } => ErrorKind::Conflict,
            BranchError::Network(_) => ErrorKind::Network,
            BranchError::Permission(_) => ErrorKind::Permission,
            BranchError::NotRepository(_) => ErrorKind::NotRepository,
            BranchError::Git(e) if e.code() == git2::ErrorCode::Auth => ErrorKind::Auth,
            _ => ErrorKind::Other,
        }
    }

    /// Kolaylık: `Err(BranchError::msg("..."))`.
    pub fn msg(m: impl Into<String>) -> Self {
        BranchError::Message(m.into())
    }
}

pub type Result<T> = std::result::Result<T, BranchError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_auth_error_maps_to_auth_kind() {
        let e = git2::Error::from_str("authentication required");
        let e = BranchError::Git(e);
        assert_eq!(e.kind(), ErrorKind::Other); // from_str → kod sınıflandırılamaz

        // Gerçek libgit2 auth hatası ErrorCode::Auth taşır.
        let raw = git2::Error::new(git2::ErrorCode::Auth, git2::ErrorClass::Callback, "x");
        assert_eq!(BranchError::Git(raw).kind(), ErrorKind::Auth);
    }
}
