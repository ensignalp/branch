//! GitHub REST katmanı: yerel sahte sunucuya karşı uçtan uca istek/yanıt testi.
//! Gerçek ağa ya da anahtarlığa dokunmaz.

use branch_core::ErrorKind;
use branch_core::github::{Gh, issues, pulls};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

type Log = Arc<Mutex<Vec<(String, String, String)>>>; // (yöntem, yol, gövde)

fn serve(routes: fn(&str, &str) -> (u16, String)) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let log: Log = Arc::default();
    let log2 = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut r = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if r.read_line(&mut line).is_err() || line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("").to_string();
            let mut len = 0usize;
            let mut auth = String::new();
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if h == "\r\n" || h.is_empty() {
                    break;
                }
                let lower = h.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("authorization:") {
                    auth = h.trim().to_string();
                }
            }
            let mut body = vec![0u8; len];
            r.read_exact(&mut body).unwrap();
            assert_eq!(
                auth.to_ascii_lowercase(),
                "authorization: bearer test-token",
                "bearer başlığı"
            );
            log2.lock().unwrap().push((
                method.clone(),
                path.clone(),
                String::from_utf8_lossy(&body).into(),
            ));
            let (code, json) = routes(&method, &path);
            let mut s = stream;
            let _ = write!(
                s,
                "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                json.len()
            );
        }
    });
    (addr, log)
}

fn routes(method: &str, path: &str) -> (u16, String) {
    match (method, path.split('?').next().unwrap()) {
        ("GET", "/repos/o/r/issues") => (200, r#"[
            {"id":1,"number":7,"title":"Hata","state":"open","html_url":"u","labels":[{"id":1,"name":"bug","color":"ff0000"}],"comments":2},
            {"id":2,"number":8,"title":"PR olan","state":"open","html_url":"u","pull_request":{"url":"x"}}
        ]"#.into()),
        ("POST", "/repos/o/r/pulls") => (201, r#"{"id":9,"number":3,"title":"Yeni","state":"open","html_url":"u","draft":true}"#.into()),
        ("GET", "/repos/o/gizli/issues") => (401, r#"{"message":"Bad credentials"}"#.into()),
        ("GET", "/repos/o/yasak/issues") => (403, r#"{"message":"Resource not accessible"}"#.into()),
        _ => (404, r#"{"message":"Not Found"}"#.into()),
    }
}

#[test]
fn issues_list_filters_pull_requests_and_sends_filters() {
    let (base, log) = serve(routes);
    let gh = Gh::new(&base, "test-token").unwrap();
    let list = issues::list(
        &gh,
        "o/r",
        issues::IssueState::Closed,
        &["bug".into(), "ui".into()],
        "",
        2,
        50,
    )
    .unwrap();
    assert_eq!(list.len(), 1, "PR'ler ayıklanmalı");
    assert_eq!(list[0].number, 7);
    assert_eq!(list[0].labels[0].name, "bug");
    let path = &log.lock().unwrap()[0].1;
    assert!(
        path.contains("state=closed")
            && path.contains("labels=bug%2Cui")
            && path.contains("page=2"),
        "{path}"
    );
}

#[test]
fn pull_create_posts_expected_body() {
    let (base, log) = serve(routes);
    let gh = Gh::new(&base, "test-token").unwrap();
    let pr = pulls::create(&gh, "o/r", "Yeni", "ozellik", "main", "açıklama", true).unwrap();
    assert_eq!(pr.number, 3);
    assert!(pr.draft);
    let body: serde_json::Value = serde_json::from_str(&log.lock().unwrap()[0].2).unwrap();
    assert_eq!(body["head"], "ozellik");
    assert_eq!(body["base"], "main");
    assert_eq!(body["draft"], true);
}

#[test]
fn http_errors_map_to_dialog_kinds() {
    let (base, _log) = serve(routes);
    let gh = Gh::new(&base, "test-token").unwrap();
    let e = issues::list(&gh, "o/gizli", issues::IssueState::Open, &[], "", 1, 10).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Auth, "401 → oturum diyaloğu: {e}");
    let e = issues::list(&gh, "o/yasak", issues::IssueState::Open, &[], "", 1, 10).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Permission, "403 → yetki diyaloğu: {e}");
    let e = Gh::new("http://127.0.0.1:9", "test-token")
        .unwrap()
        .get::<serde_json::Value>("/user", &[])
        .unwrap_err();
    assert_eq!(
        e.kind(),
        ErrorKind::Network,
        "bağlantı reddi → ağ diyaloğu: {e}"
    );
}
