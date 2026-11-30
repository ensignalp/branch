# GLM 5.3 sürümünün teknik analizi ve yapılan düzeltmeler

## 1. Başlangıç durumu

- **Yığın:** Rust 2024 workspace. `branch-core` GUI'siz çekirdek, `branch` GTK4 (gtk4-rs 0.9) arayüzü. git2 0.20, reqwest 0.13 (rustls, blocking), keyring 3.
- **Mimari:** Çekirdek senkron fonksiyonlar sunuyor. UI bunları thread'lerde çağırıp sonucu `async-channel` ile ana döngüye taşıyor. Yaklaşım sağlamdı ve korundu.
- **Derleme / test:** Proje derleniyordu, 40 çekirdek testi geçiyordu, clippy temizdi. "Çalışmıyor" hissinin nedeni derleme hatası değildi; asıl nedenler mantık hataları ve hiç bağlanmamış modüllerdi.
- **Boş dizinler:** `data/`, `docs/`, `packaging/` boştu. `.gitignore`, `icons/` ve `hicolor/` klasörlerini yok saydığı için simgeler sürüm kontrolüne giremezdi.

## 2. Kök nedenler

### 2.1 Veri kaybına yol açan çekirdek hataları

| # | Belirti | Kök neden | Düzeltme |
|---|---|---|---|
| 1 | Pull ya da fast-forward birleştirme sonrası dosyalar eski kalıyor; sonraki commit gelen değişiklikleri sessizce geri alıyor | `merge.rs` ve `sync.rs`'de önce `set_target` (HEAD ilerliyor), sonra `checkout_tree(safe)`. Safe checkout'un tabanı artık yeni HEAD olduğu için hiçbir dosyayı güncellemiyor. Test yalnızca HEAD'i kontrol ediyordu. | Sıra ters çevrildi. Teste çalışma dizini ve temiz durum kontrolü eklendi. |
| 2 | Reddedilen push "başarılı" görünüyor | `rejections.clone()` bir `RefCell`'i **kopyalıyor**, paylaşmıyor. Geri çağırmanın yazdığı liste hiç okunmuyor. Yerel taşımada ret ise `NotFastForward` hatasıyla geliyor ve `Other` olarak sınıflanıyordu. | `Rc<RefCell>` kullanıldı ve `NotFastForward` → `Permission` eşlemesi eklendi. Çıplak uzaklı uçtan uca test yazıldı. |
| 3 | Geçersiz token ya da SSH anahtarında uygulama donuyor | libgit2, reddedilen kimlik için geri çağırmayı sonsuza kadar tekrar çağırır; geri çağırma her seferinde aynı kimliği döndürüyordu. | Deneme sayaçlı `credentials_with_limit`: her kimlik türü bir kez denenir, sonra `Auth` hatası döner. |
| 4 | Fetch ilerleme sayısı hep 0 | 2 numaralı hatayla aynı `RefCell::clone` sorunu | `Rc` |
| 5 | Upstream'i olmayan dalda pull anlamsız bir libgit2 hatası veriyor | `branch_upstream_name(...)?` | Aynı adlı uzak dal varsa otomatik bağlanıyor; yoksa "önce İt ile yayınlayın" mesajı |
| 6 | OAuth cihaz akışı geçersiz kapsam istiyor | `issues`, `pull_requests` OAuth kapsamı değil | `repo read:user` |
| 7 | Birleştirme commit mesajına `# Conflicts:` satırları giriyor | `MERGE_MSG` temizlenmiyordu | `strip_comments` (git `cleanup=strip`) |

### 2.2 Arayüz hataları

| # | Belirti | Kök neden |
|---|---|---|
| 8 | Dosyaya tıklayınca diff açılmıyor | `ListBoxRow::connect_activate` yalnızca klavyeyle tetikleniyor; fare tıklaması `ListBox::row-activated` sinyalini yayıyor |
| 9 | Geçmiş detay paneli hep boş | `self.commits.clone()` bir `RefCell<Vec>`'i kopyalıyordu; kapanım hep boş listeyi görüyordu |
| 10 | Uzak dal birleştirilince yanlış dal birleşiyor | `origin/x` → `x` dönüştürülüp **yerel** `x` birleştiriliyordu |
| 11 | Spinner hiç görünmüyor ya da hiç kaybolmuyor | Sayaç artırılıyor ama görünürlük güncellenmiyordu; `Message` dönen işler sayacı hiç azaltmıyordu |
| 12 | Hata diyaloğu her zaman aynı genel metni gösteriyor | `OpDone` hatayı `String`'e çeviriyor, `ErrorKind` kayboluyordu. Auth, ağ ve yetki ayrımı UI'a hiç ulaşmıyordu. |
| 13 | Satır seçimi güvenilmez | `GestureClick` bubble fazındaydı; TextView'in kendi seçim hareketi olayı önce yakalıyordu |
| 14 | İlk push sonrası pull çalışmıyor | Push her zaman `set_upstream=false` ile çağrılıyordu |
| 15 | Tema ayarı etkisiz | Kaydediliyor ama hiç uygulanmıyordu |
| 16 | Paneller dar pencerede içeriği kesiyor | `GtkPaned` varsayılan `shrink-*-child=true`. Ayrıca 6 eşit genişlikli sekme minimum genişliği ekrandan büyük yapıyordu (1054 px). |
| 17 | Kırılgan kod | Araç çubuğu düğmeleri **etiket metniyle** aranarak bağlanıyordu (`rebind_toolbar_buttons`) |

### 2.3 İstemle örtüşmeyen, yarım bırakılmış kısımlar

Çekirdekte yazılmış ama UI'dan **hiç çağrılmayan** modüller:
- `lanes`: sanal dallar ve kurallar
- `github::*`: auth, device, repos, issues, pulls
- `repo::init`, `repo::clone`, `merge::revert`, `sync::delete_remote_branch`, `stage::discard_lines`

Sonuç olarak istemin şu gereksinimleri UI'da hiç yoktu:
- GitHub girişi
- Yayınlama
- Klonlama
- Yeni depo oluşturma
- Pull Request'ler
- Issues
- Sanal dallar
- Sürükle-bırak
- Otomatik yönlendirme
- Değişikliği commit'lere ayırma
- Revert
- Uzak dal silme
- Zorla itme onayı
- Paketleme
- Belgeler

## 3. Yapılanlar

**Çekirdek (`branch-core`)**
- 2.1'deki düzeltmeler.
- `commit::absorb_into_commit`: çalışma dizinindeki seçili dosyaları geçmişteki bir commit'e katar.
  - Sonraki commit'leri cherry-pick ile yeniden uygular.
  - Herhangi bir adımda çakışma çıkarsa hiçbir ref değişmeden durur.
  - İşlem geçmişine yazılır, geri alınabilir.
- `github::repos::{parse_full_name, full_name_for_repo, publish}`.
- `branches::checkout_remote`.
- `history::{commit_files, ref_labels}`.
- Yeni testler:
  - FF çalışma dizini kontrolü
  - push reddi / upstream / pull / zorla itme
  - commit'e bırakma ve geri alması
  - URL ayrıştırma
  - mesaj temizleme
  - `tests/github_api.rs` (sahte sunucu)

**Arayüz (`branch`)**
- `app.rs`: `UiError`, `run_bg`, `JobDone` ile doğru iş sayacı, tema uygulama.
- `window.rs`:
  - Depo menüsü: ekle, oluştur, klonla.
  - Yayınla ve Hesap düğmeleri.
  - 6 sekme.
  - Upstream'li push, ret durumunda onaylı zorla itme, ağ hatasında yeniden dene.
  - Kısayollar.
- `changes.rs`, `diff_view.rs`:
  - Tıklama düzeltmesi.
  - Satır bazlı geri atma.
  - Sürükle-bırak kaynağı.
  - Satır numaralı renkli diff.
  - Salt-okunur kip.
- `lanes.rs`: Sanal Dallar panosu ve kural diyaloğu (yeni).
- `github.rs`: Hesap, Klonla, Yeni depo, Yayınla, Issues, Pull Request'ler (yeni).
- `history.rs`:
  - Paylaşılan durum.
  - Commit diff'i.
  - Revert, buradan dal, etiket.
  - Commit'e bırakma hedefi.
- `branches.rs`: doğru uzak dal birleştirme, uzak dala geçiş, zorla silme onayı, uzak dal silme.
- `dialogs.rs`: yıkıcı onay, türe göre hata, adım adım güncellenen çakışma aracı, GitHub ayarları.

**Paketleme / belgeler:**
- Simgeler (hicolor 16–512, scalable, symbolic).
- `.desktop` (`desktop-file-validate` geçti).
- AppStream (`appstreamcli validate` geçti).
- `install.sh` ve RPM spec.
- README ve bu belge.

## 4. Elle doğrulama

Aşağıdakiler kişisel GitHub hesabı gerektirdiği için otomatik çalıştırılmadı. Test için boş bir deneme deposu kullanın.

1. 👤 → token gir → "✓ Token doğrulandı" mesajı. `secret-tool search service com.ensignsoft.Branch` kaydı göstermeli.
2. Depo ekle → Yeni yerel depo → bir dosya ekle → aşamala → commit → **Yayınla** (özel) → GitHub'da depo görünür. Başlıkta "⎇ main", Dallar'da `origin/main`.
3. Yeni dal → değişiklik → commit → PR'ler → **Yeni Pull Request** → GitHub'da PR açılır. Dosyalar sekmesinde diff görünür. Onayla veya yorum yap → **Birleştir**.
4. Issues → Yeni issue → yorum → kapat / yeniden aç → etiket filtresi.
5. GitHub web'de dosyayı düzenle; yerelde aynı satırı değiştirip commit et → İt → "İtme reddedildi" diyaloğu → Çek → çakışma aracı → çöz → tamamla → İt.
6. Token'ı GitHub'dan iptal et → Getir → "Kimlik doğrulama gerekli" diyaloğu ve "Giriş yap…" düğmesi. Ağı kes → Getir → "Ağ hatası" ve "Yeniden dene".

## 5. Bilinen sınırlar

- Sanal dallar dosya bazındadır (GitButler gibi hunk bazlı değil). Bir dosya aynı anda tek kulvarda bulunur.
- Commit'e bırakma yalnızca HEAD'in doğrusal (birleştirmesiz) geçmişinde çalışır. Push edilmiş commit'i değiştirmek zorla itme gerektirir; onay metni bunu söyler.
- PR incelemeleri tüm-PR düzeyindedir; satır içi review yorumu yoktur.
- Rebase ve cherry-pick için UI yoktur (istem kapsamı dışında).
- UI metinleri Türkçedir; `config.language` alanı ileride i18n için ayrılmıştır.

## Logo

Taslak (`docs/logo/taslak.png`): Octocat başı, Tux gövdesi, ahtapot kolları ve turuncu ayaklar. Bu ana fikir korundu. İyileştirmeler:

- **Vektör ve ölçeklenebilir:** Raster taslak yerine elle kurulmuş SVG. `docs/logo/generate_logo.py` üretir; simetri programatik olarak garanti edilir.
- **Simetri ve sadeleşme:** Taslaktaki asimetrik kollar ve kesilmiş kontur yerine iki çift simetrik kol. Vantuzlar uca doğru küçülüyor. Siyah dış gölge çerçevesi kaldırıldı, simge koyu ve açık temada kendi silüetiyle duruyor.
- **Kimlik:** Göbekte bir **git dal motifi** (mavi, beyaz ve turuncu düğümler) var. Logo artık yalnızca "GitHub + Linux" değil, "Linux için Git istemcisi" anlatıyor.
- **Okunabilirlik:**
  - Bıyıklar başın önünde ve kollardan ayrık.
  - Gözlerde parlama, yanaklarda hafif allık.
  - Ayaklar Tux oranlarında; gradyanlar daha yumuşak.
  - Yerde hafif bir gölge elipsi.
- **Tutarlı palet:** lacivert `#24324f`, turuncu `#f08a1c`, mavi `#3382f5`. Aynı renkler uygulama CSS'inde (`style.css`) ve geçmiş grafiğinin kulvar renklerinde kullanılıyor.
- **Teslim dosyaları:**
  - `scalable` SVG ve 16–512 px PNG.
  - Küçük boyutlar ve panel için tek renkli `-symbolic.svg`.
  - Uygulama kimliğiyle (`com.ensignsoft.Branch`) adlandırıldı; başlık çubuğunda, pencere simgesinde ve masaüstü girdisinde kullanılıyor.


# 0.4 — Çökme, donma ve tasarım turu

## Kök nedenler (ölçümle doğrulandı)

| Belirti | Kök neden | Çözüm |
|---|---|---|
| Depo yüklerken donma ve kapanma (1,8 GB, 20 sn CPU) | YAZILIM kökünde 26.815 değişiklik vardı. Her dosya için düğmeli, sürüklenebilir bir `ListBoxRow` kuruluyordu; Sanal Dallar sütunu aynı işi tekrar yapıyordu. Her işlemden sonra hepsi yeniden kuruluyordu. Çekirdek bu sırada yalnız 225 ms harcıyordu. | `GtkListView` ile sanallaştırma, klasör ağacı, birleştirilmiş yenileme. Sonuç: 168 MB, akıcı. |
| Klasör işlemlerinde dakikalarca bekleme (öngörülen) | `stage_paths` dosya başına `status_file`, `discard_workdir_paths` dosya başına diff üretiyordu. | Tek durum taraması ve tek diff (3.000 dosya ≈ 1 sn, test). |
| Büyük dosyada donma | Her hunk için ayrı `TextView`, sınırsız. | Eşik üstü özet kartı ve "Yine de göster". |
| Olası anlık kapanma | GTK geri çağırmasında Rust paniği programı kapatır (`panic_cannot_unwind`). Tetiklenmiş bir glib zamanlayıcısını `remove()` etmek glib-rs'te paniktir. | Zamanlayıcılar kendi kimliklerini temizler; panik kancası `crash.log` yazar. |
| Diyalog ölçüm uyarısı seli | Varsayılan yükseklik, içeriğin minimumundan küçüktü. | İçeriğe alt sınır verildi, pencere doğal boyutlanıyor. |
| Uygulama simgesi yok | GLM'nin 25 Kasım tarihli `~/.local/share/applications/com.ensignsoft.Branch.desktop` dosyası sistem girdisini gölgeliyordu (simge yolu artık yoktu, `StartupWMClass=branch`). | Dosya `.glm-yedek` olarak devre dışı bırakıldı; `install.sh` bu kalıntıları temizliyor. |

## Eklenenler

- **Çekirdek:**
  - dosya izleyici (`watch.rs`), rebase (`rebase.rs`), cherry-pick
  - geçmişte arama ve dosya geçmişi, stash önizleme
  - ilerleme ve iptal destekli fetch/pull/clone
  - yalnız fast-forward pull, force-with-lease, etiket itme
  - toplu aşamalama/geri atma, boşluk yok sayma, ayarlanabilir sayaç sınırı
  - genişletilmiş yapılandırma şeması (geriye uyumlu, testli)
- **Arayüz:**
  - sanallaştırılmış listeler, klasör ağacı, arama, çoklu seçim ve klavye kısayolları
  - yan yana diff
  - daraltılabilir yan panel
  - ana menü, Hakkında ve Kısayollar pencereleri
  - Kota düzeninde sayfalı Tercihler
  - GNOME köşe yarıçapları
  - Nautilus (portal) klasör seçici
  - otomatik getirme, odakta yenileme, masaüstü bildirimleri
  - çökme bildirimi

## Doğrulanamayanlar

- Portal seçicisinin gerçek tıklama akışı Broadway'de denenemez; GNOME oturumunda elle denenmeli (Depo seç → Var olan depoyu ekle).
- Masaüstü bildirimleri pencere arka plandayken gelir; görsel testte pencere hep "aktif" sayıldığı için gözlenmedi.
