//! Branch çekirdeği: Git motoru, sanal dallar, işlem günlüğü ve GitHub istemcisi.
//!
//! Bu kasa GTK içermez ve platform bağımsızdır; tüm işlemler senkron fonksiyonlar
//! olarak sunulur. UI katmanı bunları worker thread'lerde çağırır ve sonuçları
//! olay kanalıyla ana iş parçacığına taşır (shift-rust AppEvent deseni).
//!
//! Kritik mantık (patch yeniden kurma, graf yerleşimi) saf fonksiyonlardır ve
//! `tests/` altında gerçek geçici depolarla sınanır.

pub mod branches;
pub mod commit;
pub mod config;
pub mod diff;
pub mod error;
pub mod github;
pub mod history;
pub mod lanes;
pub mod merge;
pub mod rebase;
pub mod repo;
pub mod stage;
pub mod stash;
pub mod status;
pub mod sync;
pub mod undo;
pub mod watch;

pub use config::{AppConfig, GithubConfig, RepoEntry, UiPrefs};
pub use error::{BranchError, ErrorKind, Result};
