# If security software blocks Windows setup

Keep protection on and stop the installation. A warning alone cannot tell us whether the file is safe. Record the product, detection name, file name, SHA-256, release version and whether the warning appeared during download, setup or first launch. Remove personal paths and network details from any report. Never share your pairing code, keys or configuration.

## Check the download

Download `SiderouteSetup.exe` and `SHA256SUMS` from the same [release](https://github.com/attaberuku/sideroute/releases). In PowerShell, open their folder and run

```powershell
(Get-FileHash .\SiderouteSetup.exe -Algorithm SHA256).Hash
Select-String -Path .\SHA256SUMS -Pattern '  SiderouteSetup\.exe$'
```

Compare all 64 hexadecimal characters, ignoring case. If the line is missing, the hashes differ or you cannot verify the source, stop. A match confirms the bytes match that release. It cannot establish the publisher's identity or rule out malware.

## What setup changes

- Sideroute is unsigned. It asks for administrator access to install the app and WireGuardNT under Program Files, manage the network filter and configure Windows. It keeps pairing keys and app choices under ProgramData with access restricted to administrators and SYSTEM.
- When ProxiFyre is missing, setup downloads its 2.6.4 installer from GitHub over HTTPS, checks its pinned SHA-256 and runs it quietly. This upstream installer is unsigned. Its Windows Packet Filter driver redirects selected apps. Windows reported a valid Microsoft Windows Hardware Compatibility Publisher signature on the installed `ndisrd.sys`.
- Setup adds a Start menu shortcut, an uninstall entry and an inbound UDP block rule for Sideroute. The Sideroute task runs the tray with elevated rights for the signed-in user. Its logon trigger follows your autostart choice.
- Uninstall removes these entries, restores the previous ProxiFyre configuration and clears your app selections. It keeps your pairing unless you request a purge. When uninstalling from the installed app, Windows deletes the running executable on restart. ProxiFyre and Windows Packet Filter remain available to other apps.

If a verified file still triggers an alert, the user or maintainer can request a review through [Sophos Submit a Sample](https://support.sophos.com/support/s/filesubmission) or [Microsoft Security Intelligence](https://www.microsoft.com/en-us/wdsi/filesubmission). Choose the incorrect detection option and identify the exact file flagged. Share a sample only if you have permission.

## Türkçe

Antivirüsün kurulumu engellerse korumayı açık tut ve kurulumu durdur. Ürünün adını, uyarının tam adını, dosya adını, SHA-256 değerini, sürümü ve uyarının hangi aşamada çıktığını not et. Kişisel dosya yollarını ve ağ bilgilerini rapordan çıkar. Eşleştirme kodunu, anahtarlarını ve ayar dosyalarını paylaşma.

Aynı [sürümden](https://github.com/attaberuku/sideroute/releases) `SiderouteSetup.exe` ve `SHA256SUMS` dosyalarını indir. Klasörü PowerShell’de açıp yukarıdaki iki komutu çalıştır. Büyük ve küçük harf farkını yok sayarak 64 karakterin tamamını karşılaştır. Satır yoksa, değerler farklıysa veya kaynağı doğrulayamıyorsan devam etme. Eşleşme yalnızca dosyanın sürümdekiyle aynı olduğunu gösterir.

Sideroute imzasızdır. Program Files’a uygulamayı ve WireGuardNT’yi kurmak, ağ filtresini yönetmek ve Windows’u ayarlamak için yönetici izni ister. Anahtarlarını ve uygulama seçimlerini ProgramData’da yalnızca yöneticilerin ve SYSTEM hesabının erişebildiği bir klasörde saklar.

ProxiFyre yoksa kurulum GitHub’dan HTTPS ile imzasız ProxiFyre 2.6.4 kurulum dosyasını indirir, SHA-256 değerini doğrular ve sessizce çalıştırır. Windows Packet Filter sürücüsü seçtiğin uygulamaların trafiğini yönlendirir. Testte Windows, `ndisrd.sys` için Microsoft Windows Hardware Compatibility Publisher imzasını geçerli buldu.

Kurulum Başlat menüsüne kısayol, Ayarlar’a kaldırma kaydı ve güvenlik duvarına Sideroute için gelen UDP trafiğini engelleyen bir kural ekler. Zamanlanmış görev, uygulamayı senin hesabında yönetici yetkisiyle çalıştırır. Oturum açtığında başlayıp başlamayacağını sen seçersin.

Kaldırma işlemi bu kayıtları siler ve önceki ProxiFyre ayarlarını geri yükler. Uygulama seçimlerin silinir. Verilerini silmeyi seçmezsen eşleştirmen kalır. Kurulu uygulamadan kaldırırsan Windows çalışan dosyayı yeniden başlatınca siler. ProxiFyre ve Windows Packet Filter diğer uygulamalar için kalır.

Doğruladığın dosya hâlâ uyarı veriyorsa sen veya proje sorumlusu [Sophos](https://support.sophos.com/support/s/filesubmission) ya da [Microsoft](https://www.microsoft.com/en-us/wdsi/filesubmission) üzerinden yanlış algılama bildirimi gönderebilir. Uyarıdaki dosyayı belirt. Yalnızca paylaşma iznin olan dosyaları gönder.
