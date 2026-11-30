//! GitHub REST API entegrasyonu.
//!
//! Katmanlar:
//! - `auth`    — PAT saklama (anahtarlık + 0600 yedek dosya) ve doğrulama
//! - `device`  — OAuth cihaz akışı (config'deki kullanıcı client_id'si ile)
//! - `client`  — ortak HTTP istemcisi ve hata eşlemesi
//! - `models`  — toleranslı (serde(default)) veri modelleri
//! - `repos`   — depo listeleme/oluşturma (publish akışı)
//! - `issues`  — Issues listeleme/oluşturma/yorum/durum
//! - `pulls`   — Pull Request oluşturma/dosyalar/yorum/inceleme/birleştirme

pub mod auth;
pub mod client;
pub mod device;
pub mod issues;
pub mod models;
pub mod pulls;
pub mod repos;

pub use client::Gh;
