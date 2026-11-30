//! Değişiklik listesinin görünür satırlarını üretir (GTK'dan bağımsız, test edilir).
//!
//! Ağaç kipinde dosyalar klasörlerine göre gruplanır; tek çocuklu klasör
//! zincirleri birleştirilir (`src/ui/` gibi). Büyük listelerde klasörler
//! varsayılan olarak kapalıdır; küçüklerde açık. Kullanıcının açıp kapattığı
//! klasörler yenilemeler arasında korunur.

use branch_core::status::FileEntry;
use std::collections::{BTreeMap, HashSet};

/// Bu sayıya kadar değişiklikte klasörler varsayılan açık.
pub const AUTO_EXPAND_LIMIT: usize = 300;

#[derive(Clone, Debug)]
pub enum NodeKind {
    Folder {
        path: String,
        name: String,
        count: usize,
        expanded: bool,
    },
    File(FileEntry),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: NodeKind,
    pub depth: u32,
}

impl Node {
    /// Satırın temsil ettiği yollar: dosya için kendisi, klasör için altındaki tüm dosyalar.
    pub fn paths(&self, all: &[FileEntry]) -> Vec<String> {
        match &self.kind {
            NodeKind::File(e) => vec![e.path.clone()],
            NodeKind::Folder { path, .. } => {
                let prefix = format!("{path}/");
                all.iter()
                    .filter(|e| e.path.starts_with(&prefix))
                    .map(|e| e.path.clone())
                    .collect()
            }
        }
    }
}

#[derive(Default, Clone)]
pub struct TreeState {
    pub expanded: HashSet<String>,
    pub collapsed: HashSet<String>,
}

#[derive(Default)]
struct Dir {
    dirs: BTreeMap<String, Dir>,
    files: Vec<FileEntry>,
    count: usize,
}

fn insert(root: &mut Dir, e: &FileEntry) {
    let mut cur = root;
    cur.count += 1;
    let parts: Vec<&str> = e.path.split('/').collect();
    for part in &parts[..parts.len().saturating_sub(1)] {
        cur = cur.dirs.entry(part.to_string()).or_default();
        cur.count += 1;
    }
    cur.files.push(e.clone());
}

/// Görünür satırlar. `filter` küçük harfe çevrilmiş arama metnidir.
pub fn visible(entries: &[FileEntry], tree: bool, filter: &str, state: &TreeState) -> Vec<Node> {
    let matches = |e: &&FileEntry| filter.is_empty() || e.path.to_lowercase().contains(filter);
    let filtered: Vec<&FileEntry> = entries.iter().filter(matches).collect();
    if !tree {
        return filtered
            .into_iter()
            .map(|e| Node {
                kind: NodeKind::File(e.clone()),
                depth: 0,
            })
            .collect();
    }
    let mut root = Dir::default();
    for e in &filtered {
        insert(&mut root, e);
    }
    // Arama sırasında eşleşmeler görünsün diye tüm klasörler açık.
    let auto = filtered.len() <= AUTO_EXPAND_LIMIT || !filter.is_empty();
    let mut out = Vec::new();
    emit(&root, "", 0, auto, state, &mut out);
    out
}

fn emit(dir: &Dir, prefix: &str, depth: u32, auto: bool, state: &TreeState, out: &mut Vec<Node>) {
    for (name, sub) in &dir.dirs {
        // Tek çocuklu ve dosyasız klasör zincirlerini birleştir: a/b/c
        let mut label = name.clone();
        let mut node = sub;
        let mut path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        while node.files.is_empty() && node.dirs.len() == 1 {
            let (n, s) = node.dirs.iter().next().unwrap();
            label = format!("{label}/{n}");
            path = format!("{path}/{n}");
            node = s;
        }
        let expanded = if auto {
            !state.collapsed.contains(&path)
        } else {
            state.expanded.contains(&path)
        };
        out.push(Node {
            kind: NodeKind::Folder {
                path: path.clone(),
                name: label,
                count: node.count,
                expanded,
            },
            depth,
        });
        if expanded {
            emit(node, &path, depth + 1, auto, state, out);
        }
    }
    for f in &dir.files {
        out.push(Node {
            kind: NodeKind::File(f.clone()),
            depth,
        });
    }
}

/// Klasörün aç/kapa durumunu değiştir.
pub fn toggle(state: &mut TreeState, path: &str, currently_expanded: bool) {
    if currently_expanded {
        state.expanded.remove(path);
        state.collapsed.insert(path.to_string());
    } else {
        state.collapsed.remove(path);
        state.expanded.insert(path.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use branch_core::diff::ChangeKind;

    fn e(p: &str) -> FileEntry {
        FileEntry {
            path: p.into(),
            old_path: None,
            kind: ChangeKind::Modified,
            staged: false,
            workdir: true,
            staged_plus: 0,
            staged_minus: 0,
            workdir_plus: 0,
            workdir_minus: 0,
        }
    }

    fn names(n: &[Node]) -> Vec<String> {
        n.iter()
            .map(|n| match &n.kind {
                NodeKind::Folder { name, count, .. } => {
                    format!("{}{name}/ ({count})", "  ".repeat(n.depth as usize))
                }
                NodeKind::File(f) => format!(
                    "{}{}",
                    "  ".repeat(n.depth as usize),
                    f.path.rsplit('/').next().unwrap()
                ),
            })
            .collect()
    }

    #[test]
    fn groups_and_compresses_chains() {
        let list = vec![
            e("README.md"),
            e("src/ui/a.rs"),
            e("src/ui/b.rs"),
            e("docs/x/y/z.md"),
        ];
        let v = visible(&list, true, "", &TreeState::default());
        assert_eq!(
            names(&v),
            [
                "docs/x/y/ (1)",
                "  z.md",
                "src/ui/ (2)",
                "  a.rs",
                "  b.rs",
                "README.md"
            ]
        );
        let flat = visible(&list, false, "", &TreeState::default());
        assert_eq!(flat.len(), 4);
        let src = &v[2];
        assert_eq!(src.paths(&list), ["src/ui/a.rs", "src/ui/b.rs"]);
    }

    #[test]
    fn big_lists_start_collapsed_and_toggle_persists() {
        let list: Vec<FileEntry> = (0..26_000)
            .map(|i| e(&format!("node_modules/p{}/f{i}.js", i % 50)))
            .chain([e("a.txt")])
            .collect();
        let t = std::time::Instant::now();
        let mut st = TreeState::default();
        let v = visible(&list, true, "", &st);
        assert!(t.elapsed().as_millis() < 1500, "{:?}", t.elapsed());
        assert_eq!(names(&v), ["node_modules/ (26000)", "a.txt"]);
        toggle(&mut st, "node_modules", false);
        let v = visible(&list, true, "", &st);
        assert_eq!(v.len(), 2 + 50);
        // Arama eşleşmeleri açık gösterir.
        let v = visible(&list, true, "f7.js", &st);
        assert!(names(&v).iter().any(|n| n.ends_with("f7.js")));
    }
}
