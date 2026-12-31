# <img src="app/ui/icon.svg" width="36" alt=""> Ametist

**Kaydı bırakın, yazısını alın.**

Ses ve video kayıtlarını yazıya döken Windows programı. Dersler, toplantılar, röportajlar, WhatsApp ve Telegram sesli mesajları… Kayıtlarınız bilgisayarınızdan çıkmaz.

![Ametist'in penceresi: solda kayıtlar, sağda bir dersin metni, altta oynatıcı](assets/window.png)

## Kurulum

1. [Son sürümü indirin](https://github.com/yklcsf/ametist/releases/latest): `ametist-27.1.1-setup.exe`
2. Dosyayı açın ve kurun. Yönetici izni gerekmez.
3. İlk açılışta **İndir** düğmesine basın. Konuşmayı tanıyan dosya (874 MB) bir kez iner; sonrasında internet gerekmez.

Program imzalı olmadığı için "Windows bilgisayarınızı korudu" uyarısı çıkabilir. **Ek bilgi → Yine de çalıştır** ile açılır.

Kaldırmak için: **Windows Ayarları → Uygulamalar → Yüklü uygulamalar → Ametist**.

## Kullanım

- Dosyaları ya da bir klasörü pencereye bırakın. Yazıya dökme kendiliğinden başlar, konuşulan dil kendiliğinden bulunur.
- Metinde bir cümleye tıklayınca kayıt oradan çalar.
- **Kopyala** metnin tamamını alır. **Kaydet** düz metin, dakikaları gösteren metin ya da altyazı (`.srt`) dosyası oluşturur.
- Adlar ve terimler yanlış çıkıyorsa **Ayarlar**'da **Özel adlar ve terimler** kutusuna yazın, sonra kaydı yeniden yazıya dökün.
- Dil yanlış bulunduysa **⋯ → Yeniden yazıya dök** ile dili siz seçin.

Yaygın ses ve video türlerinin çoğu açılır: `ogg`, `opus`, `m4a`, `mp3`, `wav`, `flac`, `aac`, `wma`, `amr`, `mp4`, `mov`, `mkv`, `webm`, `avi` ve diğerleri.

Ekran kartı olan bilgisayarlarda bir saatlik kayıt birkaç dakika sürer. Ekran kartı yoksa program işlemciyi kullanır ve daha yavaş çalışır.

Program açılırken GitHub'dan son sürümün numarasına bakar, başka bilgi göndermez.

## Derleme

Windows 11, Rust, Node.js ve Visual Studio Derleme Araçları (C++ ve CMake) gerekir.

```powershell
.\build.ps1
```

## Lisans

[MIT](LICENSE). Kullanılan bileşenlerin lisansları: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)
