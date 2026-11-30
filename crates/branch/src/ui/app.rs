//! Uygulama durumu ve olay kanalı.
//!
//! UI iş parçacığı ağır iş yapmaz: tüm git/GitHub çağrıları worker thread'e
//! taşınır. İki yol vardır:
//! - `Ctx::spawn` → sonuç `AppEvent` olarak async-channel üzerinden ana
//!   döngüye döner (pencere düzeyi olaylar: durum, geçmiş, işlem sonuçları).
//! - `Ctx::run_bg` → sonuç doğrudan bir ana-iş-parçacığı kapanımına verilir
//!   (görünüme özel yüklemeler: sanal dallar, GitHub listeleri).
//!
//! Her iki yol da meşgul sayacını artırır ve iş bitince azaltır; spinner bu
//! sayaçla yönetilir.

use async_channel::Sender;
use branch_core::branches::BranchList;
use branch_core::diff::{DiffSide, FileDiff};
use branch_core::history::{CommitInfo, GraphRow};
use branch_core::status::RepoStatus;
use branch_core::{AppConfig, BranchError, ErrorKind};
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Hangi taraftaki diff'in gösterildiği.
#[derive(Debug, Clone, PartialEq)]
pub enum DiffTarget {
    /// index → workdir (aşamalanmamış değişiklikler)
    Workdir(String),
    /// head → index (aşamalanmış değişiklikler)
    Staged(String),
}

impl DiffTarget {
    pub fn path(&self) -> &str {
        match self {
            DiffTarget::Workdir(p) | DiffTarget::Staged(p) => p,
        }
    }

    pub fn side(&self) -> DiffSide {
        match self {
            DiffTarget::Workdir(_) => DiffSide::Unstaged,
            DiffTarget::Staged(_) => DiffSide::Staged,
        }
    }
}

/// Kullanıcıya gösterilecek hata: mesaj + diyalog türünü seçen sınıf.
#[derive(Debug, Clone)]
pub struct UiError {
    pub msg: String,
    pub kind: ErrorKind,
}

impl From<BranchError> for UiError {
    fn from(e: BranchError) -> Self {
        UiError {
            kind: e.kind(),
            msg: e.to_string(),
        }
    }
}

impl From<String> for UiError {
    fn from(msg: String) -> Self {
        UiError {
            msg,
            kind: ErrorKind::Other,
        }
    }
}

/// Geçmiş görünümünün verisi.
pub struct HistoryData {
    pub commits: Vec<CommitInfo>,
    pub graph: Vec<GraphRow>,
    pub labels: HashMap<String, Vec<String>>,
    pub head: Option<String>,
}

/// Ana iş parçacığına taşınan olaylar.
pub enum AppEvent {
    /// Depo listesi değişti (ekleme/çıkarma) → kenar çubuğunu yenile.
    ReposChanged,
    /// Mevcut deponun tüm görünümlerini yeniden yükle.
    RefreshAll,
    /// Depoyu kayıt listesine ekle ve seç (klonlama/oluşturma sonrası).
    OpenRepo(String),
    StatusLoaded(Result<RepoStatus, String>),
    BranchesLoaded(Result<BranchList, String>),
    DiffLoaded {
        target: DiffTarget,
        result: Result<FileDiff, String>,
    },
    /// Bir işlem bitti (stage, commit, checkout…). Ok ise yenile tetiklenir.
    OpDone {
        what: &'static str,
        result: Result<(), UiError>,
    },
    /// Kullanıcıya gösterilecek ileti; `refresh` ise verileri yenile.
    Message {
        text: String,
        refresh: bool,
    },
    /// Birleştirme/revert çakışması → çözüm diyaloğunu aç.
    Conflict {
        paths: Vec<String>,
    },
    /// `spawn` ile başlatılan bir iş bitti (meşgul sayacı).
    JobDone,
    /// Dosya izleyiciden (geciktirilmiş) değişiklik bildirimi.
    Watch(branch_core::watch::Change),
    /// İzleyici kuruldu: kip bilgisi (durum kartında gösterilir).
    WatchMode(branch_core::watch::WatchMode),
    /// Geciktirilmiş izleyici olayı: yalnız durumu yenile.
    StatusRefresh,
    /// Tercihler penceresinde bir ayar değişti.
    PrefsChanged,
    /// Geçmiş sayfasında bir dosyanın geçmişini aç.
    FileHistory(String),
    /// Ağ işlemi ilerlemesi: (metin, 0..1 oran; None = belirsiz). `None` metin = bitti.
    Progress(Option<(String, Option<f64>)>),
}

/// Paylaşılan uygulama bağlamı (yalnız ana iş parçacığında erişilir).
pub struct Ctx {
    pub tx: Sender<AppEvent>,
    pub repo_path: RefCell<Option<String>>,
    pub cfg: RefCell<AppConfig>,
    /// Bekleyen arka plan işi sayısı (spinner).
    pub busy: Cell<usize>,
    pub spinner: RefCell<Option<gtk4::Spinner>>,
    pub window: RefCell<Option<gtk4::Window>>,
    /// Süren ağ işleminin iptal bayrağı (İptal düğmesi).
    pub cancel: RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>>,
}

pub type SharedCtx = Rc<Ctx>;

impl Ctx {
    pub fn new(tx: Sender<AppEvent>, cfg: AppConfig) -> Self {
        Ctx {
            tx,
            repo_path: RefCell::new(None),
            cfg: RefCell::new(cfg),
            busy: Cell::new(0),
            spinner: RefCell::new(None),
            window: RefCell::new(None),
            cancel: RefCell::new(None),
        }
    }

    /// Tercihlerin anlık kopyası.
    pub fn prefs(&self) -> branch_core::UiPrefs {
        self.cfg.borrow().ui.clone()
    }

    /// Yapılandırmayı değiştir ve kaydet (ödünç alma kapsamı kısa tutulur).
    pub fn update_cfg(&self, f: impl FnOnce(&mut AppConfig)) {
        let snapshot = {
            let mut cfg = self.cfg.borrow_mut();
            f(&mut cfg);
            cfg.clone()
        };
        if let Err(e) = snapshot.save() {
            eprintln!("ayarlar kaydedilemedi: {e}");
        }
    }

    /// Yeni bir iptal edilebilir ağ işlemi başlat; bayrağı döndürür.
    pub fn begin_cancellable(&self) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        *self.cancel.borrow_mut() = Some(flag.clone());
        flag
    }

    /// Süren ağ işlemini iptal et.
    pub fn cancel_running(&self) {
        if let Some(f) = self.cancel.borrow().as_ref() {
            f.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Masaüstü bildirimi: yalnız pencere odakta değilken ve tercih açıkken.
    pub fn desktop_notify(&self, title: &str, body: &str) {
        if !self.cfg.borrow().ui.notifications {
            return;
        }
        let Some(win) = self.parent() else { return };
        if win.is_active() {
            return;
        }
        if let Some(app) = win.application() {
            let n = gtk4::gio::Notification::new(title);
            n.set_body(Some(body));
            n.set_icon(&gtk4::gio::ThemedIcon::new(branch_core::config::APP_ID));
            app.send_notification(None, &n);
        }
    }

    /// Diyaloglar için üst pencere.
    pub fn parent(&self) -> Option<gtk4::Window> {
        self.window.borrow().clone()
    }

    /// Kayıtlı depo yoluyla Repository açar.
    pub fn repo(&self) -> Option<branch_core::Result<git2::Repository>> {
        let p = self.repo_path.borrow().clone()?;
        Some(branch_core::repo::open(&p))
    }

    /// Depo açık mı?
    pub fn repo_or_err(&self) -> branch_core::Result<git2::Repository> {
        match self.repo() {
            Some(r) => r,
            None => Err(BranchError::msg("önce bir depo seçin")),
        }
    }

    /// Olay gönder (ana iş parçacığından).
    pub fn emit(&self, ev: AppEvent) {
        let _ = self.tx.send_blocking(ev);
    }

    /// Durum çubuğu iletisi.
    pub fn say(&self, text: impl Into<String>) {
        self.emit(AppEvent::Message {
            text: text.into(),
            refresh: false,
        });
    }

    fn job_started(&self) {
        self.busy.set(self.busy.get() + 1);
        self.sync_spinner();
    }

    pub fn job_finished(&self) {
        self.busy.set(self.busy.get().saturating_sub(1));
        self.sync_spinner();
    }

    fn sync_spinner(&self) {
        if let Some(s) = self.spinner.borrow().as_ref() {
            s.set_visible(self.busy.get() > 0);
        }
    }

    /// Bloklayan işi arka planda çalıştır, sonucu olay olarak gönder.
    pub fn spawn(&self, f: impl FnOnce() -> AppEvent + Send + 'static) {
        self.job_started();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let ev = f();
            let _ = tx.send_blocking(ev);
            let _ = tx.send_blocking(AppEvent::JobDone);
        });
    }

    /// Bloklayan işi arka planda çalıştır, sonucu ana iş parçacığında `done`'a ver.
    pub fn run_bg<T: Send + 'static>(
        self: &Rc<Self>,
        f: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(T) + 'static,
    ) {
        self.job_started();
        let (s, r) = async_channel::bounded::<T>(1);
        std::thread::spawn(move || {
            let _ = s.send_blocking(f());
        });
        let ctx = self.clone();
        glib::spawn_future_local(async move {
            if let Ok(v) = r.recv().await {
                done(v);
            }
            ctx.job_finished();
        });
    }
}

impl AppEvent {
    /// Hata, çakışmaya işaret ediyorsa Conflict olayına çevirir.
    pub fn op_event(what: &'static str, r: branch_core::Result<()>) -> AppEvent {
        match r {
            Ok(()) => AppEvent::OpDone {
                what,
                result: Ok(()),
            },
            Err(BranchError::Conflict { paths }) => AppEvent::Conflict { paths },
            Err(e) => AppEvent::OpDone {
                what,
                result: Err(e.into()),
            },
        }
    }
}

/// Dört kenara aynı kenar boşluğunu uygular (GTK4'te tek `margin` özelliği yoktur).
pub fn set_margins(w: &impl IsA<gtk4::Widget>, n: i32) {
    w.set_margin_top(n);
    w.set_margin_bottom(n);
    w.set_margin_start(n);
    w.set_margin_end(n);
}

/// Liste satırı widget'ına Rust verisi iliştir / geri al. Anahtar tür adıdır,
/// böylece yanlış türle okuma olanaksızdır (GObject veri tablosu).
pub fn attach<T: 'static>(w: &impl IsA<glib::Object>, v: Rc<T>) {
    // SAFETY: anahtar T'nin tam tür adı; aynı anahtar yalnız Rc<T> için kullanılır.
    unsafe { w.set_data(std::any::type_name::<T>(), v) }
}

pub fn attached<T: 'static>(w: &impl IsA<glib::Object>) -> Option<Rc<T>> {
    // SAFETY: bkz. `attach` — anahtar yalnız Rc<T> ile yazılır.
    unsafe {
        w.data::<Rc<T>>(std::any::type_name::<T>())
            .map(|p| p.as_ref().clone())
    }
}

/// `BoxedAnyObject` içindeki değeri kopyalar.
pub fn boxed<T: Clone + 'static>(o: &glib::Object) -> Option<T> {
    o.downcast_ref::<glib::BoxedAnyObject>()
        .and_then(|b| b.try_borrow::<T>().ok().map(|v| v.clone()))
}

/// Shift tarzı boş durum: büyük ikon, başlık, açıklama.
pub fn empty_state(icon: &str, title: &str, text: &str) -> gtk4::Box {
    let b = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    b.set_valign(gtk4::Align::Center);
    b.set_halign(gtk4::Align::Center);
    b.set_vexpand(true);
    b.set_margin_top(32);
    b.set_margin_bottom(32);
    b.add_css_class("empty-state");
    let img = gtk4::Image::from_icon_name(icon);
    img.set_pixel_size(44);
    img.add_css_class("dim-label");
    b.append(&img);
    b.append(
        &gtk4::Label::builder()
            .label(title)
            .css_classes(["title-4"])
            .build(),
    );
    if !text.is_empty() {
        b.append(
            &gtk4::Label::builder()
                .label(text)
                .wrap(true)
                .max_width_chars(48)
                .justify(gtk4::Justification::Center)
                .css_classes(["dim-label"])
                .build(),
        );
    }
    b
}

/// ListBox'taki tüm satırları kaldırır.
pub fn clear_list(list: &gtk4::ListBox) {
    while let Some(row) = list.first_child() {
        list.remove(&row);
    }
}

/// Boş liste satırı (yer tutucu).
pub fn placeholder_label(text: &str) -> gtk4::Label {
    gtk4::Label::builder()
        .label(text)
        .halign(gtk4::Align::Center)
        .margin_top(24)
        .margin_bottom(24)
        .wrap(true)
        .css_classes(["dim-label"])
        .build()
}

/// TextView'in tüm metni.
pub fn text_of(view: &gtk4::TextView) -> String {
    let b = view.buffer();
    let (s, e) = b.bounds();
    b.text(&s, &e, false).to_string()
}

/// Bağlantıyı varsayılan tarayıcıda aç.
pub fn open_url(parent: Option<&gtk4::Window>, url: &str) {
    gtk4::UriLauncher::new(url).launch(parent, gtk4::gio::Cancellable::NONE, |_| {});
}

/// Unix zaman damgasından kısa göreli süre ("3 sa önce", "2 g önce" gibi).
pub fn rel_time(epoch: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let diff = now - epoch;
    let (n, unit) = if diff < 3600 {
        (diff / 60, "dk")
    } else if diff < 86400 {
        (diff / 3600, "sa")
    } else if diff < 86400 * 30 {
        (diff / 86400, "g")
    } else if diff < 86400 * 365 {
        (diff / (86400 * 30), "ay")
    } else {
        (diff / (86400 * 365), "y")
    };
    if diff < 60 {
        "şimdi".into()
    } else {
        format!("{n} {unit} önce")
    }
}

/// ISO-8601 (GitHub) zamanını göreli süreye çevirir.
pub fn rel_iso(iso: Option<&str>) -> String {
    iso.and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| rel_time(d.timestamp()))
        .unwrap_or_default()
}

/// Görünüm tercihlerini (tema, vurgu, yoğunluk, yazı) anında uygular.
pub fn apply_look(cfg: &AppConfig) {
    crate::ui::theme::apply(crate::ui::theme::Look::from_prefs(&cfg.appearance, &cfg.ui));
}
