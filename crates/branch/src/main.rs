//! Branch — GTK4 tabanlı Git/GitHub istemcisi.

mod ui;

use gtk4::prelude::*;

const APP_ID: &str = branch_core::config::APP_ID;

/// Panik kancası: ayrıntıyı `~/.local/state/branch/crash.log` dosyasına
/// yazar ve bir işaret bırakır; sonraki açılışta kullanıcıya bildirilir.
fn install_crash_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let dir = branch_core::config::state_dir();
        let _ = std::fs::create_dir_all(&dir);
        let bt = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        let line = format!(
            "=== {} · Branch {} · iş parçacığı: {thread}\n{info}\n{bt}\n\n",
            chrono_now(),
            env!("CARGO_PKG_VERSION")
        );
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("crash.log"))
        {
            let _ = f.write_all(line.as_bytes());
        }
        let _ = std::fs::write(dir.join("crash.pending"), "1");
        default(info);
    }));
}

fn chrono_now() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| {
            chrono::DateTime::from_timestamp(d.as_secs() as i64, 0)
                .map(|t| t.to_rfc3339())
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

fn main() -> glib::ExitCode {
    install_crash_hook();
    let app = gtk4::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| {
        ui::icons::register();
        if let Some(display) = gtk4::gdk::Display::default() {
            let cfg = branch_core::config::AppConfig::load();
            ui::theme::install(
                &display,
                ui::theme::Look::from_prefs(&cfg.appearance, &cfg.ui),
            );
        }
        gtk4::Window::set_default_icon_name(APP_ID);
    });
    app.connect_activate(|app| {
        // Tek örnek: ikinci başlatma mevcut pencereyi öne getirir.
        if let Some(w) = app.active_window() {
            w.present();
            return;
        }
        ui::window::AppWindow::build(app);
    });
    app.run()
}
