//! Uygulama simgesini ve Phosphor eylem ikonlarını GResource olarak ikiliye
//! gömer (Shift ile aynı yöntem): kurulum yolundan bağımsız, her masaüstünde
//! aynı ikonlar. XML, `data/icons` içeriğinden otomatik üretilir.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/icons");
    println!("cargo:rerun-if-changed={}", data.display());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    let mut files = String::new();
    let mut add = |alias: String, rel: String, svg: bool| {
        let pre = if svg {
            r#" preprocess="xml-stripblanks""#
        } else {
            ""
        };
        files.push_str(&format!("    <file alias=\"{alias}\"{pre}>{rel}</file>\n"));
    };
    for size in [
        "16x16", "24x24", "32x32", "48x48", "64x64", "128x128", "256x256", "512x512",
    ] {
        let rel = format!("hicolor/{size}/apps/com.ensignsoft.Branch.png");
        if data.join(&rel).exists() {
            add(
                format!("icons/{size}/apps/com.ensignsoft.Branch.png"),
                rel,
                false,
            );
        }
    }
    add(
        "icons/scalable/apps/com.ensignsoft.Branch.svg".into(),
        "hicolor/scalable/apps/com.ensignsoft.Branch.svg".into(),
        true,
    );
    let actions = data.join("branch/scalable/actions");
    let mut names: Vec<String> = std::fs::read_dir(&actions)
        .expect("data/icons/branch/scalable/actions okunamadı")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".svg"))
        .collect();
    names.sort();
    for n in names {
        add(
            format!("icons/scalable/actions/{n}"),
            format!("branch/scalable/actions/{n}"),
            true,
        );
    }

    let xml = out.join("resources.gresource.xml");
    std::fs::write(
        &xml,
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gresources>\n  <gresource prefix=\"/com/ensignsoft/Branch\">\n{files}  </gresource>\n</gresources>\n"
        ),
    )
    .unwrap();
    let status = Command::new("glib-compile-resources")
        .arg(format!("--sourcedir={}", data.display()))
        .arg(format!(
            "--target={}",
            out.join("resources.gresource").display()
        ))
        .arg(&xml)
        .status()
        .expect(
            "glib-compile-resources bulunamadı (Fedora: glib2-devel, Debian: libglib2.0-dev-bin)",
        );
    assert!(status.success(), "glib-compile-resources başarısız");
}
