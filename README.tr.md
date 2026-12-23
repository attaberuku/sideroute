<p align="center">
  <img src="windows/assets/app.svg" width="112" alt="Sideroute logosu">
</p>

<h1 align="center">Sideroute</h1>

<p align="center">
  <b>Windows ve Linux için uygulama bazlı VPN.</b><br>
  Örneğin tarayıcın VPN kullanırken oyunların normal bağlantını kullanabilir.
  Seçimini değiştirmek için uygulamaları kapatman gerekmez.
</p>

<p align="center">
  <a href="https://github.com/attaberuku/sideroute/releases/latest"><img alt="Sürüm" src="https://img.shields.io/github/v/release/attaberuku/sideroute?include_prereleases&label=indir"></a>
  <a href="https://github.com/attaberuku/sideroute/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/attaberuku/sideroute/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Platformlar" src="https://img.shields.io/badge/platformlar-Windows%20%7C%20Linux-informational">
  <img alt="Lisans" src="https://img.shields.io/badge/lisans-MIT%20%2F%20Apache--2.0-blue">
</p>

<p align="center"><a href="README.md">English</a> · <a href="#hızlı-başlangıç">Hızlı başlangıç</a> · <a href="#sss">SSS</a> · <a href="docs/PROTOCOL.md">Protokol</a></p>

<p align="center">
  <img src="docs/images/windows-main-dark-tr.png" width="44%" alt="Windows’ta Sideroute. Yalnızca Reader VPN kullanıyor.">
  <img src="docs/images/linux-main-light-tr.png" width="44%" alt="Linux’ta Sideroute. Reader seçili, diğer dört uygulama doğrudan bağlanıyor.">
</p>

---

## Hızlı başlangıç

Ücretsiz Cloudflare WARP ile başlamak için kendi sunucuna ihtiyacın yok.
Dilersen [kendi sunucunu kurabilirsin](#sunucun).

**Windows 10/11** — [SiderouteSetup.exe](https://github.com/attaberuku/sideroute/releases/latest/download/SiderouteSetup.exe) dosyasını indirip çalıştır.
WARP için **Kur**’a, ardından **Sideroute’u aç**’a tıkla.
VPN kullanacak uygulamayı aç. Sideroute’ta **Çalışan uygulamalar** altında o uygulamanın anahtarını aç.
Normal bağlantıya dönmek için **Sideroute kullananlar** altında anahtarı kapat.
İlk açılışta bir kısayol seçebilir veya bu adımı atlayabilirsin.

<details>
<summary>Windows kurulum ekranı</summary>

<img src="docs/images/windows-setup-dark-tr.png" width="480" alt="Kurulumda ücretsiz WARP seçili. Kendi sunucunu Gelişmiş seçenekler’den seçebilirsin.">

</details>

**Linux** — Normal kullanıcı hesabınla bir terminal aç. Aşağıdaki komutu çalıştır ve istendiğinde
parolanı gir. Kurulum sırasında WARP otomatik olarak ayarlanır.

```sh
curl -fsSL https://github.com/attaberuku/sideroute/releases/latest/download/install-client.sh | bash
```

1. VPN kullanacak uygulamayı aç. **Sideroute** otomatik olarak açılmazsa uygulamalar menüsünden başlat.
2. **Çalışan uygulamalar** altında uygulamanın anahtarını aç. Aramak için **Ctrl+F** tuşlarına basıp adını yaz.
3. Seçimin kaydedilir. Normal bağlantıya dönmek için **Sideroute kullananlar** altında anahtarı kapat.

Her iki sistemde de **Tab** ile listeye geçebilir, ok tuşlarıyla bir uygulama seçip **Boşluk** tuşuyla anahtarı açıp kapatabilirsin.

**Hızlı menü** — Tepsi simgesine sol veya sağ tıkla. VPN’i uygulamanın tamamı için açmak veya kapatmak
üzere adına tıkla. İlk seçiminden sonra hem menüde hem pencerede **Çalışan uygulamalar** başlığı
**Çalışan diğer uygulamalar** olur. İşaretli uygulamalar en üstte. Tüm liste için **Sideroute’u aç**’ı seç.

**VPN kısayolu** — Bu tuşlar o anda kullandığın uygulama için VPN’i açıp kapatır. İlk açılışta öneriyi
kabul etmek için **Devam et**’e, kendi kısayolunu belirlemek için **Tuşları seç**’e tıkla. İstersen
**Kısayol kullanma**’yı işaretle. Seçimini **Gelişmiş seçenekler → VPN kısayolu** bölümünden
değiştirebilirsin. Güncellemeler seçimini korur. Windows’ta **Ctrl+Shift+F10**, Plasma 6’da ve desteklenen
X11 masaüstlerinde **Meta+Alt+V** önerilir. Kısayolu destekleyen diğer Wayland masaüstlerinde bu tuşlar
uygulama listesini açar.

WARP’ı denemek için seçtiğin tarayıcıda [bağlantı bilgilerini](https://www.cloudflare.com/cdn-cgi/trace) aç.
`warp=on` yazıyorsa tarayıcın WARP kullanıyor. Kendi sunucunu kullanıyorsan `ip=` satırında sunucunun adresini görürsün.

## Özellikler

- **Uygulama bazında, canlı.** Çalışan uygulamalar yeniden başlatılmadan tünele girer ve çıkar.
  Sideroute seçimlerini kaydeder ve uygulamanın yeni yoldan bağlanabilmesi için açık bağlantıları kapatmayı dener.
- **Tek adımda kurulum.** Windows'ta sıradan bir kurulum sihirbazı. Linux'ta ve sunucuda tek komut,
  artı bir eşleştirme kodu (WARP'ta o da yok).
- **Tünel koruması.**
  - Tünel düşerse yönlendirilen bağlantılar kesilir. Windows’ta bunun için ProxiFyre filtresinin
    çalışması gerekir. Kurallar değişirken Sideroute, yolunu bildiği seçili uygulamaların yeni
    bağlantılarını geçici olarak engeller. Sınırlamalar aşağıda.
  - Windows’ta etkin filtre, seçilen uygulamaların yeni IPv6 internet bağlantılarını engeller. Sınırlamalar aşağıda.
  - Yerel ağ adresleri (yazıcı, NAS) yerelde kalır.
- **Güvenli eşleştirme.** Anahtarlar cihazında üretilir, özel anahtar cihazdan hiç çıkmaz.
  Eşleştirme kodu sunucunun sertifikasını sabitler.
- **Sistemine uyar.** Windows'ta uygulama penceresi, simge ve kısayol. Linux’ta uygulama penceresi ve
  sistem tepsisi, KDE Plasma’da ayrıca pencere menüsü ve kısayol.
- **Küçük ve açık.** Rust ile yazıldı, WireGuard üzerine kurulu, MIT / Apache-2.0 çift lisanslı.

## Nasıl çalışır

```mermaid
flowchart LR
    subgraph PC["Bilgisayarın"]
        A["Seçtiğin uygulamalar<br/>(tarayıcı, Discord, ...)"]
        B["Geri kalan her şey"]
        S["Sideroute"]
    end
    A --> S
    S == "WireGuard tüneli" ==> E["VPS'in<br/>veya Cloudflare WARP"]
    E --> I(("İnternet"))
    B -- "normal bağlantı" --> I
```

- **Linux.** Uygulamanın tüm süreç ağacı kendi systemd slice'ına taşınır; root gerekmez ve uygulama
  çalışmaya devam eder. nftables bu slice'tan çıkan bağlantıları işaretler. İşaret, tek rotası
  WireGuard arayüzü ve bir `unreachable` yedeği (kill switch) olan bir yönlendirme tablosunu seçer.
  Uygulamanın kendi gönderdiği DNS sorguları da tünele yönlendirilir.
- **Windows.**
  - Tüneli bir WireGuard bağdaştırıcısı (wireguard-nt) taşır.
  - ProxiFyre, seçilen uygulamaları Sideroute içindeki küçük bir SOCKS5 sunucusuna yönlendirir.
  - Bu sunucu bağlantıları tünel bağdaştırıcısına sabitler. Windows diğer trafik için normalde
    fiziksel bağdaştırıcıyı tercih eder.
- **Eşleştirme.** Sunucunun tek kullanımlık kodu adresini, bir gizli değeri ve TLS sertifikasının
  parmak izini taşır. İstemci yalnızca WireGuard açık anahtarını gönderir ve tünel ayarlarını
  alır. Ayrıntılar [docs/PROTOCOL.md](docs/PROTOCOL.md)'de. WARP modunda ise Cloudflare'in kendi
  API'si üzerinden cihaz kaydı yapılır; WARP uygulamasına gerek kalmaz.

## WARP mı, kendi sunucun mu?

| | Cloudflare WARP | Kendi sunucun (VPS) |
|---|---|---|
| Ücret | ücretsiz | bir VPS, ayda birkaç € |
| Kurulum | yok | sunucuda tek komut |
| Çıkış konumu | yakındaki bir Cloudflare noktası, ortak IP'ler | VPS'inin ülkesi, kendi IP'si |
| Trafiğini kim taşır | Cloudflare | sen (ve VPS sağlayıcın) |
| Ağlar engelleyebilir mi | bazen | nadiren |

İstediğin zaman geçiş yapabilirsin:

- **Windows:** **Gelişmiş seçenekler** → **Cloudflare WARP kullan** ya da **Sunucumla eşleştir…**. Kodu yapıştırıp **Eşleştir**’e tıkla. Sunucunu kurulum sırasında da seçebilirsin.
- **Linux:** Sideroute → *Gelişmiş seçenekler* → *Cloudflare WARP kullan* veya *Sunucumla eşleştir*. Kodu yapıştır ve masaüstündeki parola penceresinden onayla.

## Kullanım

### Windows

- Başlat’tan **Sideroute**’u aç veya tepsi menüsünden **Sideroute’u aç**’ı seç. Pencerede
  bağlantı durumu, kayıtlı uygulamalar ve açık uygulamalarda arama kutusu var. Pencereyi
  kapatsan da Sideroute çalışır. **Ayrıntılar**, kapsanan yolları ve işlemleri gösterir.
  Canlı IPv4 TCP internet bağlantılarının yolu hedefe göre tahmin edilir. Aynı adrese ve
  bağlantı noktasına bağlanan uygulamalar karışabilir. UDP listelenmez. Bağlantı ayarları,
  sorun giderme raporu, güncelleme ve çıkış **Gelişmiş seçenekler** menüsünde.
- Bazı dizüstü bilgisayarlarda **F10** için **Fn** tuşunu da basılı tutman gerekir. 0.3.2’den
  güncellediğinde **Ctrl+Alt+V** korunur. Yazı yazarken veya başka bir uygulamada sorun yaşarsan kısayolu değiştir.
- Windows bazı kısayolları doğrudan onları kullanan uygulamaya gönderir. **Tuşları seç**’e tıklayıp
  tuşlara bastığında bir şey olmazsa başka bir tuş birleşimi dene.
- Simge boştayken gri bir çizgi, uygulamalar VPN kullanırken mor bir ok, bağlantı sorununda turuncu bir ünlem gösterir.
- Tepsi menüsünde bağlantı durumunu ve trafiği görebilirsin. **Gelişmiş seçenekler** altında WARP, panodaki
  kodla eşleştirme, sorun giderme raporu ve **Güncellemeleri denetle** var. İstersen GitHub’daki indirme
  sayfasını açabilirsin. **Çık** tüm uygulamaları doğrudan bağlantıya döndürür.
- Bilinen bir kurulum klasöründen uygulama seçtiğinde **klasördeki ve alt klasörlerindeki
  tüm çalıştırılabilir dosyalar** tünele girer. Filtre etkinken güncelleyiciler ve adı değişen yardımcılar
  ilk istekten itibaren kapsanır. Discord’un sürüm klasörleri tek kuralı paylaşır. Mağaza
  uygulamalarında paket adı sürümler boyunca geçerlidir (aynı adı kullanan tüm yayıncılar).
- Tanınmayan veya ortak konumlarda dosya yolu kullanılır. ProxiFyre yol içinde arama yapar.
  Bu yüzden sonu `Test.exe` olan bir yol `Test.exe2.exe` ile de eşleşebilir. Sadece adla
  kaydedilmiş eski bir seçim, tek bir çalışan dosya yolu bulunana kadar tüm kopyaları
  kapsar. Gerekirse ilgili uygulamayı yeniden seç.
- Klasör dışındaki yardımcılar algılanana kadar doğrudan bağlanabilir veya hiç algılanmayabilir.
  Kaydedilen yardımcı yolu tüm çağıranları etkiler. Filtre üst işleme göre seçim yapamadığı
  için klasör dışındaki ortak WebView2 işlemleri otomatik olarak eklenmez.
- WireGuardNT bir UDP bağlantı noktası kullanır. Kurulum Windows Güvenlik Duvarı’nda kurulu
  Sideroute için dışarıdan başlatılan UDP trafiğini engeller. Kaldırma işlemi bu kuralı siler.
- Kurulum internet erişimi gerektirir. ProxiFyre eksikse 2.6.4 sürümü GitHub’dan indirilir ve
  çalıştırılmadan önce SHA-256 değeri doğrulanır. GitHub engelliyse bu sürümü ayrıca kurup
  kurulumu yeniden çalıştır. Güncelleme varsayılan olarak eşleştirmeyi korur.
- Kaldırmak için Ayarlar → Uygulamalar → Sideroute yolunu izle.
  Bağlantıyı unutmak için **Eşleştirmemi ve anahtarlarımı da sil** seçeneğini işaretle. **Kaldır**’a tıkla.
  ProxiFyre ve Windows Packet Filter
  paylaşılan bileşenlerdir. Başka yazılım kullanmıyorsa bunları ayrıca kaldırabilirsin.

Yönetici terminalinde `SiderouteSetup.exe setup --quiet [--warp | --code KOD] [--no-autostart] [--no-shortcut]` çalıştır.
Sessiz kurulum sormadan önerilen kısayolu kullanır. Kısayolu kapatmak için `--no-shortcut` ekle.
Anahtarları ve ayarları da silmek için `SiderouteSetup.exe uninstall --quiet --purge` kullan.

### Linux

**Sideroute**’u aç ve istediğin uygulamanın anahtarını aç. Pencereyi kapatsan da seçimin geçerli kalır.
Uygulamayı göremiyorsan önce masaüstü menüsünden aç. Plasma 6’da başlık çubuğuna sağ tıklayıp
*Bu uygulama için Sideroute’u aç/kapat* seçeneğini de kullanabilirsin. Sistem Ayarları’nda yaptığın
kısayol değişikliklerini Sideroute’ta da görürsün.

X11’de kısayol için XCB tuş simgeleri ve XRes gerekir. Etkin pencerenin yerel bir uygulamaya ait olduğu
doğrulanamazsa uygulama listesi açılır. Diğer Wayland masaüstlerinde GlobalShortcuts v2 ve uygulama
kaydı destekleniyorsa kısayol uygulama listesini açar. Tuşları masaüstünün açtığı pencerede onayla.
Masaüstün verdiğin izni kaldırma sonrasında da hatırlayabilir. Kısayol desteği yoksa Sideroute penceresini
kullan. Plasma dışında 0.3.2’den güncellediğinde sen seçene kadar kısayol kapalı kalır.

#### Gelişmiş seçenekler

**Ayrıntılar** her uygulamanın süreçlerini ve açık TCP ve UDP soketlerini gösterir. Etiketler
yönlendirme kuralını belirtir. Paketlerin ulaştığını doğrulamaz. Sabit bir hedefi olmayan UDP
soketinin rotası hedefe göre değişebilir. Bu ekranı paylaşma. Sunucu değiştirmek veya adresleri
gizlenmiş bir rapor almak için **Gelişmiş seçenekler**’i aç.

```bash
sideroute toggle firefox      # süreç adı veya PID ile; geri almak için tekrar
sideroute run discord         # bir uygulamayı doğrudan tünelin içinde başlat
sideroute status              # tünel durumu ve içindeki uygulamalar
sideroute status --verbose    # süreçler, adresler ve yönlendirme kuralları
sideroute off                 # tüm uygulamaları geri al ve tüneli kapat
sideroute pair                # bir sunucuyla eşleştir ya da WARP için Enter
sideroute report              # IP adresleri gizlenmiş bağlantı raporu
sideroute uninstall           # istemciyi, yerel anahtarları ve eşleştirmeyi kaldır
```

Linux ve sunucu komutları için `install-client.sh` ve `install-server.sh` dosyalarını içeren bir
sürüm gerekir. 0.1.0 sürümünde bu dosyalar yoktur. Kurulum sırasında yeni bir sürüm çıksa
bile kurucu, kendi sürüm etiketine ait paketi ve sağlama toplamlarını indirir.

Kurucu, systemd, cgroup v2, sudo ve grafik polkit aracısı bulunan, yazılabilir Debian 12+, Ubuntu 24.04+,
güncel Fedora, Arch ve openSUSE Tumbleweed sistemlerini hedefler (x86_64 veya aarch64). PyQt6 ve Python GIO desteği dahil gerekli
dağıtım paketlerini kurar. Anahtar, ağ arayüzü ve güvenlik duvarı kuralları bilgisayarda ortak
olduğu için yalnızca bir masaüstü hesabı kurulum yapabilir. Sunucu için ayrı bir makine kullan. Eşleştirmeyi koruyarak güncellemek için aynı komutu tekrar çalıştır. WARP kaydını
atlamak için sondaki `bash` yerine `bash -s -- --no-pair` yaz. Kaldırma işlemi dağıtım paketlerini
silmez. Kendi sunucunu kullanıyorsan cihazın yetkisini sunucudan da kaldır.

Plasma’da ve AppIndicator etkin olan Ubuntu’da oturum açınca tepsi simgesi görünür.
Standart GNOME gibi tepsisi olmayan bir masaüstünde Sideroute, Uygulamalar menüsünden
nasıl açacağını bir kez gösterir. Pencereyi
kapatınca yönlendirme sürer. *Gelişmiş seçenekler → Çık* seçeneği, Sideroute’u veya oturumunu yeniden
açana kadar doğrudan bağlantıya döner. *Seçimleri temizle ve tüm uygulamaları doğrudan bağla* (`sideroute off`) listeyi
temizler. Kaldırma işlemi seçimleri, otomatik başlatmayı ve yerel eşleştirmeyi de siler.

Sideroute seçimlerini `~/.config/sideroute/apps.json` içinde saklar. Eşleşen masaüstü birimlerini,
Flatpak kimliklerini, Snap paketlerini ve tanıdığı kurulum klasörlerini gruplar. Discord başlatıcısı
ve sürüme göre değişen medya yardımcıları buna dahildir. Adında sürüm numarası olan AppImage
dosyalarını aynı klasörde yenileyebilirsin. Diğer uygulamalarda dosya yolu kullanılır. Dosya taşınırsa
veya adı değişirse **Ayrıntılar**’ı denetle. Ortak yorumlayıcılar, terminal oturumları ve uygulamanın
kullanıcı birimleri dışında başlatılan yardımcılar algılanmayabilir.

**Yeni bir süreç algılanmadan önce doğrudan bağlanabilir.** Kullanıcı servisi yeni birimleri dinler
ve saniyede bir yeniden tarar. İnternete açık TCP bağlantılarını yenilemeyi ve sabit hedefi olmayanlar
dahil açık UDP soketlerini yönlendirmeyi dener. Erişim kısıtlamaları bunu engelleyebilir. Gönderilmiş
veriler geri alınamaz. İlk bağlantıdan itibaren tüneli kullanmak için uygulamayı tamamen kapatıp
`sideroute run KOMUT` ile başlat. Alt süreçler aynı rotayı devralır.

Flatpak, Snap ve AppImage uygulamalarında ayrı ağ ad alanları, erişim
kısıtlamaları ve harici ağ servisleri geçişi engelleyebilir. Çıkış adresini uygulamada doğrula.
Bazı QUIC istemcileri UDP paketlerini toplu gönderir. İlk ağ arayüzünde gönderim sağlama toplamı
desteği olmayan bir sanal makinede curl’ün toplu HTTP/3 gönderimleri başarısız oldu. Tek tek
gönderilen QUIC paketleri çalıştı.
Tünel açıkken başka VPN kullanmaktan veya nftables kurallarını silmekten kaçın.

### Sunucun

Debian veya Ubuntu sunucunda bu komutu çalıştır. Kurulum sonunda eşleştirme kodunu ve QR kodunu görürsün.

```sh
curl -fsSL https://github.com/attaberuku/sideroute/releases/latest/download/install-server.sh | sudo bash
```

```bash
sudo sideroute-server pair            # yeni eşleştirme kodu (--name ETİKET, --ttl DAKİKA)
sudo sideroute-server list            # eşleşmiş cihazlar ve en son ne zaman görüldükleri
sudo sideroute-server revoke laptop   # ad, tünel adresi veya açık anahtar ile
sudo sideroute-server status
```

- **Gereksinimler:**
  - KVM tabanlı bir VPS'te Debian 11+ veya Ubuntu 20.04+ (OpenVZ/LXC konteynerlerinde WireGuard
    çalışmaz).
  - Genel bir IPv4 adresi.
  - Sağlayıcının güvenlik duvarında açık **UDP 51820** ve **TCP 51821**.
- Kurulum betiğini güvenle tekrar çalıştırabilirsin: günceller ve cihazlarını korur.
- Kendi WireGuard arayüzünü ve güvenlik duvarı kurallarını ekler. Mevcut WireGuard, Docker ve
  Tailscale kurulumlarına dokunmaz.

## SSS

**Uygulamaları yeniden başlatmak gerekiyor mu?**
Genellikle hayır. İndirme veya görüşme yeniden bağlanabilir. Linux’ta eski rotayı kullanmaya devam eden bir bağlantı varsa uygulamayı yeniden başlat.

**İnterneti yavaşlatır mı?**
Yalnızca tüneldeki uygulamalar sunucu veya WARP üzerinden biraz daha uzun bir yol izler. WireGuard'ın
kendi yükü çok azdır. Geri kalan her şeye dokunulmaz.

**Sunucu şart mı?**
Hayır, WARP sunucusuz çalışır. Kendi sunucun sana sabit bir çıkış ülkesi verir ve trafiğini üçüncü
taraflardan uzak tutar.

**Cloudflare veya VPS sağlayıcım neyi görebilir?**
Tünelin öbür ucunu kim işletiyorsa, tüneldeki uygulamaların hangi adreslerle konuştuğunu görebilir.
Normalde internet sağlayıcının görebildiği kadarını. İçeriği yine HTTPS korur.

**Antivirüs veya Google Drive kurulum dosyasına virüs diyor.**
Henüz imzalanmamış olan kurulum dosyası bir ağ sürücüsü kurar. Bu işlem uyarılara yol açabilir.
Antivirüsü açık tut. Yalnızca projenin sürüm sayfasından indir ve dosyayı sürümün `SHA256SUMS`
listesiyle karşılaştır. Değerler farklıysa veya indirmeyi doğrulayamıyorsan devam etme.
[Kurulumun neleri değiştirdiğini ve yanlış algılamayı nasıl bildireceğini öğren.](docs/false-positives.md#türkçe)

**GoodbyeDPI veya zapret ile çalışır mı?**
Sideroute kullanırken onları kapat. Ağ paketlerini değiştirdikleri için tünelden geçen bağlantıları
bozarlar; tünel zaten trafiği DPI'dan gizler. Sideroute onları çalışırken bulursa uyarır.

**Başka bir VPN açıkken çalışır mı?**
Aynı bilgisayarda tüm trafiği yakalayan bir VPN ile birlikte kullanım test edilmedi.

## Sorun giderme

- **Windows:** simge → *Gelişmiş seçenekler → Sorun giderme raporu*. Bir metin raporu açılır. İçinde üç test isteği
  (doğrudan tünelden, Sideroute'un proxy'sinden ve tünelsiz) ve tüneldeki uygulamaların bağlantılarından
  tüneli atlayan olup olmadığının kontrolü var; kayıtlar da ekli. Bir sorun bildirirken ekle; kendi
  IP adresin raporda gizlenir.
- **Linux:** *Gelişmiş seçenekler* → *Sorun giderme raporu* veya `sideroute report`, doğrudan ve etkin tünel üzerinden
  Cloudflare’a giden HTTPS isteklerini karşılaştırır. Adresleri, adları, anahtarları ve ham günlükleri
  içermez. WARP kurulamazsa pencereden yeniden dene veya kendi sunucunla eşleştir.
- **Tünele alınan bir uygulama yüklenmiyorsa:** onu tamamen kapat (bildirim alanından da) ve listede
  dururken yeniden aç.

## Güvenlik ve gizlilik

- **Anahtarlar.**
  - Her cihaz kendi WireGuard anahtar çiftini üretir ve yalnızca açık anahtar gönderilir.
  - Linux'ta özel anahtarı yalnızca root okuyabilir (`/etc/sideroute`, mod `0600`).
  - Windows'ta yalnızca SYSTEM ve Yöneticiler okuyabilir (`%ProgramData%\Sideroute`).
- **Eşleştirme.**
  - Kod, sunucunun kendinden imzalı TLS sertifikasını sabitler; aradaki biri başka bir sunucu
    yutturamaz.
  - 100 bitlik gizli değer tek kullanımlıktır ve 15 dakikada geçersiz olur.
  - Sunucu yalnızca özetini saklar; yanlış denemeler yavaşlatılır ve sınırlandırılır.
- **Yetkiler.**
  - Linux'ta root gerektiren ağ kurulumunu `sideroute-helper` yapar. Bir sudoers kuralı yalnızca
    onun `up`, `down`, `status` ve `kill-sockets` komutlarını şifresiz çalıştırmaya izin verir;
    masaüstünde eşleştirme için polkit parola ister.
  - Yardımcı aldığı her şeyi doğrular: sunucudan gelen değerler `wg`/`ip`/`nft`'ye ulaşmadan önce
    kontrol edilir, süreç numaraları da çağıran kullanıcıya ait olmalıdır.
  - Windows'ta tepsi uygulaması zamanlanmış bir görevle yönetici olarak çalışır.
- **Bağlantı kesilirse**
  - Linux’ta tüneldeki trafik yalnızca tünelden çıkabilir.
  - Windows’ta kesintisiz bir bağlantı engeli (kill switch) yoktur. ProxiFyre filtreleme yaparken simge uygulaması veya tünel durursa yönlendirilen
    bağlantılar kesilir. *Çık* doğrudan bağlantıyı geri getirir. Oturum açarken filtre başlamadan önce,
    ya da filtre beklenmedik şekilde durursa seçili uygulamalar **doğrudan bağlanabilir**.
    Sideroute filtreyi yeniden başlatırken Windows, yolunu bildiği seçili uygulamaların dışarıya
    yeni TCP ve UDP bağlantılarını IPv4 ve IPv6’da engeller. Bilgisayarın kendi içindeki bağlantılar
    bundan etkilenmez. Yeniden başlatma başarısız olsa bile işlem bittiğinde veya işlemi yapan
    program kapandığında engel kalkar. Dosya yolu o anda bilinmeyen yardımcılar, yeni sürümler veya
    dosya adıyla seçilmiş uygulamalar doğrudan bağlanabilir. Açık bağlantılar kopabilir veya
    koruma dışında kalabilir. IPv4 TCP bağlantılarını yenilemek gönderilmiş verileri geri
    alamaz. Mevcut IPv6 oturumlarında, tanımlanamayan işlemlerde ve parçalanmış IPv6 paketlerinde
    bu koruma yoktur. [ProxiFyre](https://github.com/wiresock/proxifyre/blob/v2.6.4/docs/configuration.md)
    normal IPv6 bağlantılarını engeller ve seçilen uygulamalar IPv4’e dönebilir.
- **DNS.**
  - Linux'ta tüneldeki bir uygulamanın kendi gönderdiği DNS sorguları tünelden gider.
  - İşletim sisteminin uygulama adına yaptığı sorgular normal DNS'ini kullanır: Windows'ta her zaman,
    Linux'ta `nss-resolve` ile. Bağlantıların kendisi yine tünelden geçer. Senin için önemliyse
    uygulamada DNS-over-HTTPS'i aç. Windows, ProxiFyre bağlantıyı görmeden önce ortak bir hizmetle
    adları çözebilir. Bu hizmeti değiştirmek diğer uygulamaları da etkileyeceği için Sideroute
    sistem DNS ayarlarına dokunmaz.
- **Sunucu yalıtımı.** Tünel istemcileri sunucunun özel ağlarına (Docker, Tailscale, bulut meta veri
  servisi) ve birbirlerine erişemez.
- **Yerel proxy.** Windows'ta Sideroute'un SOCKS5 proxy'si `127.0.0.1:40871`'de şifresiz dinler. Aynı
  bilgisayardaki başka uygulamalar da onu kullanabilir.
- **WARP.** WARP, Cloudflare'in tüketici servisidir. [Koşulları](https://www.cloudflare.com/application/terms/)
  geçerlidir ve API'si değişebilir.

Fikirler ve katkılar memnuniyetle karşılanır.

Bir güvenlik açığı bulduysan lütfen gizli olarak bildir; bkz. [SECURITY.md](SECURITY.md).

## Derleme

```bash
cargo build --release
cargo test
tests/e2e-netns.sh          # sunucu + Linux istemcisi, ağ ad alanlarında, root gerekmez
tests/warp-live.sh          # Linux istemcisi, gerçek Cloudflare WARP'a karşı (internet gerekir)
scripts/build-windows.sh    # SiderouteSetup.exe, Linux'ta çapraz derlenir (clang + lld + llvm-mingw)
```

Klasör yapısı ve üçüncü taraf bileşenlerin listesi için [İngilizce README](README.md#building)'ye
bak.

## Lisans

Sideroute, [MIT](LICENSE-MIT) veya [Apache-2.0](LICENSE-APACHE) lisansıyla, seçim senin olmak üzere
dağıtılır.
