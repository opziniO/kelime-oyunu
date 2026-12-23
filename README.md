# Kelime Oyunu (Elo) — Pardus ETAP (TÜBİTAK Projesi)

Tamamen **Rust (`eframe`/`egui` + OpenGL `glow`)** ile geliştirilmiş, 4 GB RAM ve 2. nesil Intel i3 mobil işlemcili Pardus ETAP akıllı tahtalarda bile akıcı çalışan, **FACEIT seviye halkalı**, **CS2 Premier tarzı asimetrik Elo sistemli**, **okullar arası sıralamalı**, **teneffüs zamanlayıcılı** ve **tek tıkla `.deb` kurulabilir** İngilizce kelime oyunu.

---

## Öne Çıkan Özellikler

* **Kelime Havuzu (`assets/words.json`):**
  * Gönderilen 4 kitap bölümündeki **200 kelime** (`book_s4_p1`–`p4`)
  * Fotokopi quiz kağıtlarındaki **44 ekstra kelime** (`quiz_sheet`)
  * Seviye dengesi için eklenen A1, A2, A2+, C2 ve IELTS 9.5 kelimeleriyle **toplam 360+ kelime**
  * **Seviye koruması:** Seviye 1 (A1) oyuncusuna asla B2/C1/C2 kelime çıkmaz.
* **FACEIT / CS2 Premier Tarzı Elo Sistemi:**
  * Seviye 1–10 halkası (`1450 Elo = Seviye 7`) ve **4.000+ Elo = IELTS 9.5 Efsanesi**.
  * Seri yaptıkça sorular zorlaşır; Elo yükseldikçe kazanılan puan düşer, yanlışta kesilen puan çok ağırlaşır (4.000 üstü neredeyse imkânsızdır).
  * **SM-2 benzeri ağırlık:** Yanlış yapılan kelimeler daha sık tekrar karşımıza çıkar.
* **Oyun Modları:** `KARIŞIK`, `ENG → TR`, `TR → ENG`, `BOŞLUK`, `SÜREYE KARŞI`
* **Sansürlü `?` İpucu:** Örnek cümledeki hedef kelime sansürlenir ve cevabın harf iskeleti (`E _ _ R _`) gösterilir.
* **Rozet Sistemi (`SEÇİLEN` vitrini dahil):**
  * `SCHOOLER` (Seviye 3 ve altına düşenlere)
  * `2026` (Herkese açık)
  * `SÜREYE KARŞI` (Süreye karşı modunda 10+ soru veya 5 seri)
  * `1.000 SORU` (Toplam 1.000 soru çözenlere)
  * `SEZON 1.Sİ`, `SEZON 4.SÜ`, `SEZON 7.Sİ` (Sıralamada 1., ilk 4, ilk 7)
* **Ayarlardan Yönetilebilen Otomasyon (Pardus Akıllı Tahta):**
  * **Bildirimler** (açık/kapalı)
  * **Teneffüste Otomatik Aç** (açık/kapalı + doğrudan uygulama içinden **Zil Saatleri** düzenleme; `systemd --user` zamanlayıcısını yönetir ve kapalıysa `--auto-launch` sessizce çıkar)
  * **3 dk Hareketsizlikte Kapat** (açık/kapalı; son 15 saniyede dokunarak iptal edilebilen geri sayım uyarısı gösterir)
* **Dünya & Okullar Arası Sıralama (`≡`):**
  * İlk açılışta **İsim**, **Doğum Tarihi (`GG.AA.YYYY`)** ve **Okul Adı** sorar.
  * Firebase Realtime Database REST API ile arka planda (arayüzü dondurmadan) eşitlenir; okul interneti engellerse veya URL boşsa **çevrimdışı lokal modda** kesintisiz çalışır.

---

## Klasör Yapısı (GitHub Reposu İçin Hazır)

```text
kelime-oyunu-pardus/
├── .github/workflows/build-deb.yml   # GitHub'a pushlayınca otomatik .deb derler
├── Cargo.toml                        # Rust bağımlılıkları (OpenGL glow, rustls)
├── assets/
│   ├── words.json                    # Tüm kelime havuzu
│   ├── firebase_config.json          # Firebase RTDB URL ayarı
│   ├── anitkabir.png                 # <-- Sen ekleyeceksin (1920x1080 önerilir)
│   └── badges/                       # <-- 7 rozet PNG dosyanı buraya at
├── packaging/
│   ├── build_deb.sh                  # Lokal .deb oluşturucu
│   ├── desktop/kelime-oyunu.desktop  # Uygulamalar menüsü kısayolu
│   ├── systemd/                      # Teneffüs servis ve timer şablonları
│   └── DEBIAN/                       # control, postinst, prerm
└── src/
    ├── main.rs                       # Arayüz, oyun ekranı, ayarlar, idle auto-close
    ├── models.rs                     # Veri yapıları ve save/load
    ├── elo.rs                        # Elo, seviye, IELTS, rozet ve ağırlıklı seçim
    ├── firebase.rs                   # Arka plan HTTP senkronizasyonu
    └── sys_integration.rs            # systemd --user otomasyon kontrolü
```

---

## Adım Adım Kullanım (Windows'tan GitHub'a & Pardus'a)

### 1. Görselleri Ekle
* Arka plan fotoğrafını **`assets/anitkabir.png`** (en fazla 1920×1080) olarak koy.
* 7 rozet dosyanı **`assets/badges/`** içine şu isimlerle at:
  * `schooler.png`, `sezon_1.png`, `sezon_4.png`, `sezon_7.png`, `2026.png`, `sureye_karsi.png`, `1000_soru.png`

### 2. Firebase Bağla (İsteğe Bağlı)
* Mevcut Firebase projende **Realtime Database** oluştur (konum: Europe-West1).
* URL'yi **`assets/firebase_config.json`** içindeki `"database_url"` alanına yapıştır (örnek: `"https://projem-default-rtdb.europe-west1.firebasedatabase.app"`).
* Boş bırakırsan uygulama yine çalışır (çevrimdışı lokal sıralama).

### 3. GitHub Reposu Oluştur ve `.deb` Al
1. GitHub'da yeni bir repo oluştur (ör. `kelime-oyunu-pardus`).
2. Bu klasörün içindeki **tüm dosya ve klasörleri** (`.github` klasörü dahil!) repoya yükle / pushla.
3. GitHub'da **Actions** sekmesine gir → **`Build Pardus DEB`** çalıştırmasını bekle.
4. Yeşil tik çıkınca içine girip en alttaki **Artifacts → `kelime-oyunu-pardus-deb`** dosyasını indir ve ZIP'ten `.deb` dosyasını çıkar.
5. *(Kalıcı sürüm yayınlamak için repo içine `v1.0.0` etiketi/tag pushlarsan otomatik Release oluşur.)*

### 4. Pardus Akıllı Tahtaya Tek Tıkla Kur
* İndirdiğin **`kelime-oyunu-pardus_1.0.0_amd64.deb`** dosyasına **çift tıkla** → **Pardus Paket Kurucu / Yükle** butonuna bas.
* *(Terminalden kurmak istersen: `sudo apt install ./kelime-oyunu-pardus_1.0.0_amd64.deb`)*
* Kurulumdan sonra **Uygulamalar → Eğitim → Kelime Oyunu (Elo)** kısayolundan açabilirsin.
* Teneffüs saatlerini ve otomatik aç/kapat ayarlarını doğrudan uygulama içindeki **⚙ Ayarlar** ekranından değiştirebilirsin!
* Tahtada grafik sorunu (siyah ekran) yaşarsan test için: `LIBGL_ALWAYS_SOFTWARE=1 kelime-oyunu`

### Not (Eski Pardus 21 / Debian 11 Tahtalar İçin)
GitHub Actions varsayılan olarak **`ubuntu-22.04`** (glibc 2.35) kullanır; bu **Pardus 23 (Debian 12 / glibc 2.36)** ve üstüyle tam uyumludur. Tahtan daha eski **Pardus 21 (Debian 11)** ise, `.deb` dosyasını doğrudan bir Debian 11/Pardus 21 makinede `./packaging/build_deb.sh` çalıştırarak üretebilirsin.
