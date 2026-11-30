<p align="center">
  <img src="data/icons/hicolor/256x256/apps/com.ensignsoft.Branch.png" width="160" alt="Branch logosu">
</p>

<h1 align="center">Branch</h1>
<p align="center">Linux için GTK4 Git ve GitHub istemcisi. Klasik Git ve Gitte iş akışlarını, GitButler tarzı sanal dalları ve GitHub Desktop tarzı GitHub entegrasyonunu terminal gerektirmeden bir araya getirir.</p>

![Değişiklikler](docs/screenshots/01-degisiklikler.png)

> [!WARNING]
> **Proje durumu: yarım kaldı (0.5.0 önsürüm).** Geliştirme bu noktada durduruldu. Çekirdek ve arayüz derleniyor, testler geçiyor, ancak aşağıdaki kısımlar tamamlanmadı ya da gerçek kullanımda doğrulanmadı. Günlük işte kullanmadan önce bunları göz önünde bulundurun.

### Neler çalışıyor (testli)
- Git çekirdeği:
  - durum, satır/hunk aşamalama, commit/amend
  - dallar ve etiketler, birleştirme ve çakışma çözümü
  - revert, cherry-pick, etkileşimsiz rebase
  - stash, fetch/pull/push (güvenli zorla itme dahil)
  - geri alma günlüğü
- Sanal dallar: kulvarlar, kurallarla otomatik yönlendirme, kulvar commit'i, değişikliği commit'e bırakma.
- Büyük depolar: sanallaştırılmış listeler, klasör ağacı, dosya izleyici. 26.000+ değişiklikli depoda yaklaşık 170 MB bellek.
- GitHub REST katmanı: sahte sunucuya karşı testli.
- Shift ile aynı tasarım sistemi, Ayarlar penceresi.

### Yarım kalanlar / doğrulanmayanlar
- **GitHub uçtan uca akışlar** (gerçek hesapla yayınlama, PR açma/inceleme/birleştirme, issue işlemleri) yalnızca sahte sunucuyla test edildi; gerçek bir hesapla hiç denenmedi.
- **Nautilus (portal) klasör seçicisi** ve **masaüstü bildirimleri** gerçek oturumda elle doğrulanmadı.
- Sanal dallar **dosya bazında** çalışıyor; GitButler'daki gibi hunk bazlı ayırma yok.
- PR incelemesi tüm-PR düzeyinde; **satır içi yorum** yok. Rebase **etkileşimsiz**; squash/reword/sıralama yok.
- Arayüz **yalnızca Türkçe**; çeviri katmanı yok.
- Paketleme yalnızca RPM ve `install.sh`; **Flatpak yok**.
- Klonlamada iptal düğmesi yok (getir/çek'te var). PR/Issues listeleri ilk 100 kaydı gösteriyor, sayfalama yok.
- Kodda görsel test için geliştirici kancaları duruyor (`BRANCH_SNAPSHOT_DIR`, `BRANCH_START_PAGE`, `BRANCH_SHOT_EXTRA`); normal kullanımda etkisizler.

## Varsayımlar ve teknoloji yığını

| Karar | Seçim | Gerekçe |
|---|---|---|
| Dil | **Rust 2024** | Bellek güvenliği, tek ikili dosya, git2/reqwest olgun kütüphaneleri |
| GUI | **GTK4 (gtk4-rs 0.9, GTK ≥ 4.12)** + Ensignsoft tasarım sistemi | Shift ile aynı yığın ve görünüm. libadwaita kullanılmaz; bu yüzden `GtkDialog` bilinçli olarak kullanılıyor (4.10'da deprecated, 4.x boyunca destekleniyor). |
| Git motoru | **libgit2 (git2 0.20)**, statik gömülü | Sistemde `git` CLI gerekmez; tüm işlemler kütüphane çağrısıdır |
| GitHub | **REST v3 (reqwest + rustls)** | Issues, PR, depo oluşturma ve inceleme uç noktaları |
| Gizli bilgi | **Sistem anahtarlığı (Secret Service: GNOME Keyring / KWallet)** | Anahtarlık yoksa 0600 izinli yedek dosya kullanılır ve UI bunu kullanıcıya açıkça söyler |
| Paketleme | `install.sh` (~/.local), RPM spec, .desktop + AppStream | Fedora 44'te doğrulandı; diğer dağıtımlarda aynı bağımlılıklar yeterli |

Uygulamaya hiçbir hesap bilgisi, kişisel veri ya da OAuth `client_id` gömülü değildir. OAuth cihaz akışı yalnızca kullanıcı **kendi** OAuth uygulamasının Client ID'sini Ayarlar'a girerse görünür. Varsayılan giriş yolu Personal Access Token'dır.

## Tasarım

Branch'in arayüzü **Shift ile birebir aynı tasarım sistemini** kullanır:

- **Tek kaynak:** Shift'in CSS kuralları `crates/branch/src/ui/shift_rules.css` dosyasında, Shift'in `theme.rs` dosyasından programla aktarılmış hâlde durur; yalnızca sınıf ve renk adları `shift` → `branch` olarak değişti. Branch'e özgü bileşenler (diff, sanal dal sütunları, dosya rozetleri) `branch_rules.css` dosyasında aynı deyimlerle yazıldı.
- **Palet:** quick-send `QsPalette` (koyu `#111214` / açık `#f2f3f7`).
- **Vurgu rengi:** masaüstü vurgusu ya da Shift'in 7 renk kutucuğu.
- **Köşeler:**
  - pencere köşesi 18 px (Yok / 12 / 15 / 18 / 20)
  - yüzen kartlar 15 px (6 / 10 / 12 / 15 / 18)
  - kartlar 16, düğme ve girdiler 10, menüler 14 px; hepsi Ayarlar'dan değiştirilebilir
- **Yerleşim:**
  - 3 px boşluklu, gölgeli yüzen kenar çubuğu kartı
  - kenar çubuğu Shift'teki gibi `Ctrl+B` ile 240 ms'de sağa kayarak gizlenip açılır
  - sayfalar arası 220 ms crossfade, Ayarlar sekmeleri arasında 240 ms kayma
- **Animasyonlar:**
  - açılır menü ve toast için "pop" (170–220 ms)
  - kart, liste ve diff hunk'ları için "rise" (260–360 ms)
  - liste satırları için "fade" (180 ms)
  - düğmeye basınca küçülme (`scale(0.97)`)
  - yumuşak geçişli hover ve odak halkaları
- **Bileşenler:**
  - Uiverse tarzı anahtarlar, segmentli denetimler
  - başlıksız kart mesaj diyalogları (onay ve hata)
  - ikonlu, kısayol rozetli ana menü
  - Shift düzeninde Ayarlar penceresi (Görünüm, Davranış, Git, GitHub, Gelişmiş, Hakkında)
- **Başlık çubuğu:** GNOME benzeri masaüstlerinde Branch çizer (Ayarlar → Başlık çubuğu ile değiştirilebilir). Pencere boyutu ve kenar çubuğu durumu hatırlanır.
- **İkonlar:** Phosphor (MIT), ikiliye gömülü.

Görsel doğrulama oturumu etkilemeden yapılır: `tools/shell-shot.sh` Branch'i yalıtılmış, başsız bir GNOME Shell (Wayland) içinde çalıştırıp her sayfanın görüntüsünü alır. Gerçek kare saati olduğu için animasyonlar tamamlanır.

## Mimari

```
branch/
├── crates/branch-core/        GUI'siz çekirdek (senkron, test edilebilir)
│   └── src/
│       ├── repo.rs            aç / init / klonla / özet / checkout
│       ├── status.rs, diff.rs durum, unified diff modeli, yama üretimi
│       ├── stage.rs           dosya / hunk / satır bazlı stage, unstage, discard
│       ├── commit.rs          commit, amend, absorb_into_commit (commit'e bırak)
│       ├── history.rs         geçmiş, graf kulvar yerleşimi, commit dosyaları, ref rozetleri
│       ├── branches.rs        dal/etiket CRUD, uzak dala geçiş, upstream
│       ├── merge.rs           birleştirme, çakışma listesi/çözümü, revert, iptal
│       ├── stash.rs           kaydet / uygula / pop / sil
│       ├── sync.rs            fetch / pull / push, kimlik geri çağırması, ret eşlemesi
│       ├── lanes.rs           sanal dallar: kulvar durumu, glob kuralları, apply_lane
│       ├── undo.rs            JSONL işlem günlüğü ve geri alma
│       ├── rebase.rs          etkileşimsiz rebase (başlat / devam / iptal)
│       ├── watch.rs           .gitignore'a saygılı dosya izleyici (notify + ignore)
│       ├── config.rs          ~/.config/branch/config.toml (atomik yazma)
│       ├── error.rs           BranchError → ErrorKind (Auth/Network/Permission/Conflict…)
│       └── github/            auth (anahtarlık), device (OAuth), client, models,
│                              repos (liste/oluştur/publish/URL ayrıştırma), issues, pulls
└── crates/branch/             GTK4 arayüzü
    └── src/ui/
        ├── app.rs             Ctx, AppEvent, spawn / run_bg iş sayacı, tema
        ├── window.rs          başlık çubuğu, depo kenar çubuğu, 6 sekme, senkronizasyon
        ├── changes.rs         Değişiklikler: sanallaştırılmış ağaç/düz liste, çoklu seçim, commit
        ├── filetree.rs        görünür satır hesabı (klasör ağacı, testli)
        ├── prefs.rs           sayfalı Tercihler penceresi
        ├── portal.rs          XDG portal klasör seçici (Nautilus)
        ├── diff_view.rs       hunk kartları, satır seçimi, salt-okunur kip
        ├── lanes.rs           Sanal Dallar panosu (sürükle-bırak, kurallar)
        ├── history.rs         commit grafiği, detay, revert / dal / etiket, commit'e bırak
        ├── branches.rs        Dallar ve etiketler
        ├── github.rs          Hesap, Klonla, Yeni depo, Yayınla, Issues, Pull Request'ler
        ├── dialogs.rs         onay / yıkıcı onay / türe göre hata / çakışma / geri alma / stash / ayarlar
        ├── theme.rs, accent.rs Ensignsoft tasarım sistemi, masaüstü vurgu rengi
        ├── icons.rs, toast.rs gömülü Phosphor ikonları, toast bildirimi
        └── devshot.rs         BRANCH_SNAPSHOT_DIR geliştirici ekran görüntüsü kancası
```

**Veri akışı.** UI iş parçacığı hiçbir zaman engellenmez. Her git ya da GitHub çağrısı bir worker thread'de çalışır:
- `Ctx::spawn` sonucu `AppEvent` olarak async-channel'a koyar; pencere olay döngüsü görünümleri günceller.
- `Ctx::run_bg` sonucu doğrudan bir ana-iş-parçacığı kapanımına verir (sekmeye özel yüklemeler, diyaloglar).
- İkisi de meşgul sayacını artırıp azaltır; başlık çubuğundaki spinner bu sayaçla yönetilir.
- Hatalar `UiError { msg, kind }` olarak taşınır, `dialogs::show_error` türe göre çözüm sunar:
  - Auth → "Giriş yap…"
  - Network → "Yeniden dene"
  - Conflict → "Çakışmaları çöz…"
  - Permission → açıklama; push reddinde açık onaylı zorla itme

## Özellikler (istem gereksinimleriyle eşleşme)

| Gereksinim | Nerede |
|---|---|
| Yerel depo oluşturma / ekleme / klonlama | Kenar çubuğu → **Depo ekle** menüsü (klonda ilerleme çubuğu ve GitHub depo listesi) |
| Satır ve hunk bazlı stage / unstage / discard | Değişiklikler → diff kartları: hunk düğmeleri, `+`/`−` satırlarına tıklayıp "N satırı aşamala / geri at / çıkar" |
| Commit geçmişi ve görsel graf | **Geçmiş**: kulvar grafiği, dal/etiket rozetleri, HEAD halkası, commit diff'i |
| Dal / etiket yönetimi | **Dallar**: oluştur+geç, uzak dala geç (izleyen dal), yeniden adlandır, sil (birleştirilmemişse ikinci onay), uzak dal sil, birleştir (--no-ff), etiket ekle/sil |
| Stash | Değişiklikler → "Stash'e al…" / "Stash listesi" (uygula, uygula ve kaldır, sil) |
| Push / pull / fetch | Başlık çubuğu. İlk push'ta upstream kurulur; ret durumunda "önce çek" önerisi ve onaylı **zorla it** |
| Sanal (paralel) dallar | **Sanal Dallar** panosu: sütunlar arası sürükle-bırak, her sütunu kendi dalına tek tıkla commit |
| Değişikliği commit'lere ayırma | Dosyayı **Geçmiş**teki bir commit'in üzerine bırak → o commit'e katılır, sonraki commit'ler yeniden yazılır |
| Kurala göre otomatik yönlendirme | Sanal Dallar → "Otomatik yönlendirme kuralları" (glob, örn. `docs/**`) |
| Kenar çubuğu | Shift'teki gibi yüzen kart; `Ctrl+B` / `F9` / başlık düğmesi ile kayarak gizlenir ve açılır, durumu hatırlanır |
| Klasör seçimi | Masaüstü portalı: GNOME'da Nautilus seçicisi (pencereye bağlı); portal yoksa GTK seçicisi |
| Cherry-pick ve rebase | Geçmiş → Cherry-pick; Dallar → "Üzerine rebase…". Çakışmada çözüm aracı açılır, "Tamamla" devam eder |
| Geçmişte arama | Mesaj, yazar, e-posta, SHA; Değişiklikler'den "Dosya geçmişi" |
| Stash önizleme | Stash listesinde seçili stash'in diff'i |
| Güvenli geri alma / işlem geçmişi | Başlıktaki ↶ ya da Ctrl+Z: commit, amend, stage, discard, dal/etiket silme, sanal dal commit'i, commit'e bırakma |
| GitHub kimlik doğrulama | Hesap (👤): PAT doğrulama → anahtarlık; isteğe bağlı OAuth cihaz akışı; çıkış |
| Tek tıkla yayınlama | **Yayınla** (uzak adresi olmayan depolarda görünür): depo oluştur, origin ekle, upstream ile it |
| Pull Request oluştur / incele | **PR'ler**: liste ve filtre, konuşma, dosya diff'leri, yorum / onay / değişiklik iste, merge/squash/rebase, yeni PR (itilmemiş dalı önce iter) |
| Issues | **Issues**: durum + etiket filtresi, başlık / #numara araması, detay, yorum, kapat / yeniden aç, yeni issue |
| Hata yönetimi (GUI) | Çakışma çözüm aracı (bizim / onların / ikisi / elle), türe göre hata diyalogları, ağ hatasında yeniden dene |
| Yıkıcı işlemlerde açık onay | Zorla it, dal ve uzak dal silme, tümünü geri at, hunk/satır geri atma, stash silme, birleştirme iptali |

Kısayollar (tam liste: menü → Klavye kısayolları, `Ctrl+?`):
`Ctrl+,` tercihler · `Ctrl+B` / `F9` kenar çubuğunu gizle/göster · `F5` yenile · `Ctrl+Z` işlem geçmişi · `Ctrl+Shift+F` getir · `Ctrl+Shift+P` çek · `Ctrl+P` it · `Alt+1…6` sayfalar.
Değişiklikler listesinde: `Boşluk` seçilenleri aşamala/çıkar · `Delete` geri at · `Ctrl+Enter` commit.

## Büyük depolar ve kararlılık

Önceki sürüm büyük depolarda (ör. 26.000+ değişiklikli bir çalışma dizini) her dosya için ayrı bir widget kurduğundan 1,8 GB belleğe çıkıp donuyor, GNOME "yanıt vermiyor" diyerek kapatıyordu. Şimdi:

- **Sanallaştırılmış listeler.** Değişiklikler, sanal dal sütunları ve Geçmiş `GtkListView` kullanır; yalnızca görünen satırlar oluşur.
- **Klasör ağacı.** Değişiklikler klasörlere katlanır (`node_modules/` → tek satır, büyük listelerde kapalı başlar).
- **Klasör işlemleri.** Klasörü aşamalamak, çıkarmak ve geri atmak tek seferde yapılır (3.000 dosya ≈ 1 sn, testli).
- **Büyük diff.** Eşik üstündeki diff'ler önce özet kartı olarak gelir ("Yine de göster").
- **Geçmiş sayfalı yüklenir.** Kaydırdıkça 400'er commit gelir.
- **Dosya izleyici.** `.gitignore`'a saygılı, klasör bazında çalışır. Sınır aşılırsa yalnız `.git` izlenir. Olaylar 450 ms geciktirilir; aynı türden yenilemeler birleştirilir.
- **Uzun ağ işlemleri.** Getirme, çekme ve klonlamada ilerleme ve İptal düğmesi var.
- **Çökme günlüğü.** Beklenmedik kapanma `~/.local/state/branch/crash.log` dosyasına yazılır, sonraki açılışta bildirilir.

| Ölçüm (YAZILIM kökü, 26.815 değişiklik) | Önce | Şimdi |
|---|---|---|
| En yüksek bellek | 1,8 GB | 168 MB |
| Davranış | donma, kapanma | akıcı, ağaç kapalı açılır |
| Sentetik: 30.001 dosya + 120.000 satırlık diff (düz liste) | — | 216 MB, diff özet kartı |

Ölçüm aracı: `cargo run --release -p branch-core --example bench -- <depo>`.

## Tercihler

Kenar çubuğu → Ayarlar (`Ctrl+,`). Shift'in Ayarlar penceresi düzeninde altı sekme var:

- **Görünüm:**
  - tema (sistem/açık/koyu)
  - vurgu rengi (masaüstü / logo mavisi / özel renk)
  - yoğunluk (rahat/sıkı), yazı boyutu
  - diff: yazı tipi, satır numaraları, kaydırma, yan yana görünüm, boşluk farklarını gizleme, sekme genişliği
- **Genel:**
  - açılışta son depo
  - odakta yenileme
  - otomatik getirme (5/15/30/60 dk)
  - masaüstü bildirimleri
  - klasör ağacı
- **Git:**
  - kimlik, varsayılan dal adı
  - pull stratejisi (merge / yalnız fast-forward), `--no-ff` varsayılanı
  - güvenli zorla itme (force-with-lease)
  - commit özeti uyarı sınırı, commit şablonu
- **GitHub:**
  - hesap, sunucu adresleri, OAuth Client ID
  - yeni depoların gizliliği, PR'ların taslak açılması
- **Gelişmiş:**
  - dosya izleyici kipi ve klasör sınırı
  - satır sayımı ve büyük diff eşikleri
  - işlem geçmişini temizleme
  - yapılandırma ve çökme günlüğü klasörleri

Görünüm ayarları anında, davranış ayarları pencere kapanınca uygulanır.

## Kurulum

Derleme bağımlılıkları (libgit2 ve libssh2 statik olarak gömülür; `glib-compile-resources` ikonları gömmek için gerekir):

```bash
# Fedora
sudo dnf install cargo rust gcc glib2-devel gtk4-devel openssl-devel dbus-devel pkgconf-pkg-config
# Debian / Ubuntu (GTK ≥ 4.12: Ubuntu 24.04+)
sudo apt install cargo rustc build-essential libglib2.0-dev-bin libgtk-4-dev libssl-dev libdbus-1-dev pkg-config
# Arch
sudo pacman -S rust gtk4 openssl dbus pkgconf
```

Rust ≥ 1.85 gerekir (edition 2024).

```bash
cargo run -p branch                 # geliştirme (simgeler data/icons'tan yüklenir)
./packaging/install.sh              # ~/.local altına derle ve kur (menüde "Branch")
./packaging/install.sh --uninstall
rpmbuild -bb packaging/branch.spec --define "_srcdir $PWD"   # RPM
```

`dist/branch-0.1.0-*.rpm` eski GLM derlemesidir. Simge adı uyuşmazlığı içerir; kullanmayın.

## GitHub kurulumu

1. Uygulamada 👤 → **Token oluştur…** düğmesi GitHub'da `repo` ve `read:user` kapsamları seçili token sayfasını açar.
2. Token'ı yapıştırın → **Doğrula ve kaydet**. `GET /user` ile doğrulanır ve sistem anahtarlığına yazılır (servis `com.ensignsoft.Branch`, hesap `github`). Doğrulamak için: `secret-tool search service com.ensignsoft.Branch`.
3. İsteğe bağlı: tarayıcıyla giriş için GitHub → Settings → Developer settings → OAuth Apps'te "Device Flow" etkin bir uygulama oluşturun. Client ID'yi ⚙ Ayarlar → GitHub'a girin.
4. HTTPS uzak adreslerde push/pull bu token'ı kullanır. SSH uzak adresleri `ssh-agent`'taki anahtarı kullanır.
5. GitHub Enterprise: ⚙ Ayarlar'da API/Web adreslerini değiştirin.

## Doğrulama

```bash
cargo build --workspace                      # beklenen: Finished, 0 uyarı
cargo clippy --workspace --all-targets       # beklenen: 0 uyarı
cargo test --workspace                       # beklenen: 54 (çekirdek) + 2 (arayüz ağacı) + 3 (github_api) passed
```

Testler gerçek geçici depolarla ve yerel bir sahte HTTP sunucusuyla çalışır; ağa ya da anahtarlığa dokunmaz:
- stage/discard yamaları, commit/amend, commit'e bırakma ve geri alması
- birleştirme: fast-forward çalışma dizinini de günceller, çakışma + çözüm, iptal, revert
- push reddi → `Permission`, upstream kurulumu, pull birleştirmesi, zorla itme (yerel çıplak uzak)
- sanal dallar: bölme, takipsiz dosya taşıma, çakışmada geri sarma
- GitHub: issue listesinden PR ayıklama ve filtre parametreleri, PR gövdesi, 401 → Auth / 403 → Permission / bağlantı reddi → Network

**Görsel doğrulama (oturumu etkilemeden):**

```bash
gtk4-broadwayd :7 &
GDK_BACKEND=broadway BROADWAY_DISPLAY=:7 GSETTINGS_BACKEND=memory \
XDG_CONFIG_HOME=/tmp/bcfg XDG_DATA_HOME=/tmp/bdata \
BRANCH_SNAPSHOT_DIR=/tmp/shots cargo run -p branch
# beklenen: /tmp/shots/01-degisiklikler.png … 07-birlestirme.png (+ açık diyaloglar), sonra çıkış
# Tarayıcı bağlı olmayan Broadway'de kare saati durur; temiz görüntü için her
# sayfayı ayrı çekin: BRANCH_START_PAGE=changes|lanes|history|branches|pulls|issues
```

| Sanal Dallar | Geçmiş |
|---|---|
| ![](docs/screenshots/02-sanal-dallar.png) | ![](docs/screenshots/03-gecmis.png) |
| **Kenar çubuğu gizli (Ctrl+B)** | **Ayarlar** |
| ![](docs/screenshots/07-kenar-cubugu-gizli.png) | ![](docs/screenshots/08-ayarlar.png) |
| **Dallar** | **Onay diyaloğu** |
| ![](docs/screenshots/04-dallar.png) | ![](docs/screenshots/10-onay-diyalogu.png) |
| **30.001 dosya + büyük diff** | **Issues (boş durum)** |
| ![](docs/screenshots/09-buyuk-depo.png) | ![](docs/screenshots/06-issues.png) |

GitHub uçtan uca senaryoları (gerçek publish, PR, issue) kişisel token gerektirir. Bu yüzden otomatik olarak çalıştırılmadı; adımlar için [docs/ANALIZ.md](docs/ANALIZ.md#elle-doğrulama) dosyasına bakın.

## Logo

Kullanıcının GitHub Octocat + Linux Tux birleşimi taslağından (`docs/logo/taslak.png`) türetilmiş vektör logo: `data/icons/hicolor/scalable/apps/com.ensignsoft.Branch.svg`. Ayrıntılar için [docs/ANALIZ.md](docs/ANALIZ.md#logo) dosyasına bakın.

![Taslak → nihai](docs/logo/once-sonra.png)
