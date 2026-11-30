//! Performans ölçümü: `cargo run --release -p branch-core --example bench -- <depo>`
//! Büyük depoda çekirdek çağrılarının süresi ve izleyici kipi.
use std::time::Instant;
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let t = Instant::now();
    let repo = branch_core::repo::open(&path).unwrap();
    println!("open: {:?}", t.elapsed());
    let t = Instant::now();
    let st = branch_core::status::status(&repo).unwrap();
    println!("status: {:?}  entries={}", t.elapsed(), st.entries.len());
    let t = Instant::now();
    let h = branch_core::history::history(&repo, 1000).unwrap();
    let g = branch_core::history::compute_graph(&h);
    println!(
        "history+graph: {:?}  commits={} maxlanes={}",
        t.elapsed(),
        h.len(),
        g.iter()
            .map(|r| r.before.len().max(r.after.len()))
            .max()
            .unwrap_or(0)
    );
    let t = Instant::now();
    let b = branch_core::branches::list(&repo).unwrap();
    println!(
        "branches: {:?}  local={} remote={} tags={}",
        t.elapsed(),
        b.local.len(),
        b.remote.len(),
        b.tags.len()
    );
    let t = Instant::now();
    let (tx, rx) = std::sync::mpsc::channel();
    let _w = branch_core::watch::watch(
        repo.workdir().unwrap(),
        repo.path(),
        6000,
        true,
        move |m| tx.send(m).unwrap(),
        |_| {},
    )
    .unwrap();
    let mode = rx.recv().unwrap();
    println!("watch setup: {:?}  {:?}", t.elapsed(), mode);
    let t = Instant::now();
    let l = branch_core::history::ref_labels(&repo);
    println!("ref_labels: {:?} {}", t.elapsed(), l.len());
}
