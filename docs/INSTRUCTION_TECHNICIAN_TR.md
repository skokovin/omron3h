# TALİMAT — Saha testi: CANSA boru bükme makinesi + cnc-hmi programı

Makine başındaki teknisyen içindir. Baştan önce bir kez okuyun.
Toplam süre: yaklaşık 15 dakika + bükme süresi.

4 adım yapacaksınız:

1. Programı başlatın.
2. Bir reçete seçin ve makineye yükleyin ("Makineye Yükle").
3. Makineyi otomatik moda alın ("Otomatik").
4. Fiziksel START BENDING tuşuna basın — makine bükmeye başlar.

Bunları yaparken program bir günlük dosyası (log) yazar ve ayrı bir betik
makine denetleyicisi (PLC) ile olan tüm ağ haberleşmesini kaydeder.
Dosyaları sonra bize geri gönderirsiniz (bölüm 8).

---

## 0. GÜVENLİK — önce bunu okuyun

- Makine GERÇEK BİR BORUYU DÜKEMEKTEDİR. Bükme bölgesini boş tutun.
- Makinenin ACIL DURDURMA tuşu elinizin altında olmalıdır.
- Hareket eden makine parçalarına dokunmayın. Bükme sırasında ellerinizden
  uzak durun.
- Yalnızca makine sahibinin/işleticisinin izniyle çalışın.
- Bir şey yanlış gelirse (ses, koku, yanlış hareket, arıza lambası):
  ACIL DURDURMA'ya basın, sonra başka hiçbir şey yapmayın ve dosyaları
  bize gönderin (bölüm 9).
- Tuşlara tekrar tekrar basarak bir şeyi "düzeltmeye" ÇALIŞMAYIN.
  Önce günlük (log), sonra fotoğraf, sonra mesaj.

---

## 1. Teslim klasöründe ne var

| Dosya | Nedir |
|-------|-------|
| `cnc-hmi.exe` | program (doğrudan çalıştırmayın — başlatıcıyı kullanın) |
| `RUN_FIELD.bat` | başlatıcı: programı doğru modda açar |
| `CAPTURE.bat` | ağ kaydedici (ÖNCE bunu, YÖNETİCİ olarak çalıştırırsınız) |
| `assets/` | program kaynakları + reçeteler — SİLMEYİN ve TAŞIMAYIN |
| `README.md` | program ayrıntıları (referans için) |
| `FIELD_TEST_CHECKLIST.md` | ayrıntılı kontrol listesi (referans için) |
| `field_log.txt` | program başladığında otomatik oluşur |

KLASÖRÜ TAMAMEN taşıyın/kopyalayın (örneğin USB belleğe ve geri).
Tek tek dosyaları klasör dışına çıkarmayın.

---

## 2. Başlamadan önce (2 dakika)

1. Bilgisayar Windows 10 veya 11 (64-bit) olmalı ve makine ağ kablosuna
   bağlı olmalıdır.
2. Ağı kontrol edin: Başlat menüsü → `cmd` yazın → Enter → siyah pencereye
   `ping 192.168.250.1` yazın → Enter.
   `Reply from 192.168.250.1 ...` ve %0 kayıp yanıtları görünmelidir.
   Yanıt YOK → DURUN, pencerenin fotoğrafını çekin, bize gönderin (bölüm 9).
3. Bu bilgisayarda Yönetici (Administrator) yetkisi gerekir (CAPTURE.bat
   için için). Bilmiyorsanız makine sahibine sorun.

---

## 3. Adım 0 — ağ kaydedicisini başlatın (PROGRAMDAN ÖNCE)

1. Teslim klasöründe: `CAPTURE.bat` üzerinde sağ tıklayın →
   **"Yönetici olarak çalıştır"**.
2. Bir pencere açılır ve kaydın başladığını yazar.
   Bu pencereyi EN SONA kadar (bölüm 7, madde 5) KAPATMAYIN.
3. Pencere Yönetici yetkisi hatası gösterirse → sağ tıklayıp tekrar
   "Yönetici olarak çalıştır" seçin.
4. Makinenin farklı bir IP adresi varsa (sahibine sorun), bunun yerine
   Yönetici komut penceresinden `CAPTURE.bat <IP>` komutunu çalıştırın.

---

## 4. Adım 1 — programı başlatın

1. `RUN_FIELD.bat` dosyasına çift tıklayın.
2. Programın ana penceresinin açılmasını bekleyin.
3. Durum çubuğundaki bağlantı göstergesine bakın: **Connected** (yeşil)
   göstermelidir.
   Ping çalışırken kırmızı / "bağlantı yok" → DURUN, ekran görüntüsü alın,
   bize gönderin (bölüm 9).
4. Program makine başlatma iznini otomatik olarak verir (iç bayrak
   `StartEN_psw=1`). Bu normaldir — sizin bir şey yapmanız gerekmez.
   Programı artık kapatmayın.

---

## 5. Adım 2 — reçeteyi seçin ve makineye yükleyin

1. Ana ekranda **"Reçete Sayfası"** düğmesine tıklayın.
2. Reçete listesi görünür. Bir reçeteye tıklayarak seçin.
   (Reçeteler teslimatın `assets/recipe` klasöründen gelir.)
3. Alttaki **"Makineye Yükle"** düğmesine tıklayın.
   - Düğme pasifse → reçete seçili değil ya da bağlantı yok. Reçeteyi
   tekrar seçin / Adım 1'i kontrol edin.
4. Bir onay penceresi açılır: reçete adını ve satır sayısını gösterir.
   Seçtiğiniz reçete olduğunu doğrulayın → **"Yükle"** düğmesine tıklayın.
5. Yükleme bitene kadar bekleyin. Program reçeteyi makine denetleyicisine
   yazar. Birkaç saniye sürebilir.
6. Başarı = program yükleme sonucunu hata olmadan bildirir.
   Herhangi bir hata / kırmızı mesaj → DURUN, ekran görüntüsü alın, bize
   gönderin. Yüklemeyi bir kez daha YINELEMAYIN.

---

## 6. Adım 3 — otomatik mod

1. **"Menü"** düğmesine tıklayın (ana menüye geri dönün).
2. **"Otomatik Çalışma"** düğmesine tıklayın.
3. Otomatik ekranda **"Otomatik"** düğmesine tıklayın.
4. Bir onay penceresi açılır (otomatik adım bayrağı `Adim_Bukum=1`
   yazılır) → onaylayın (penceredeki onay düğmesine tıklayın).
5. Sonucu bekleyin: hata olmadan yazılmalıdır.
6. Makine panosunda/göstergesinde kontrol edin: makine artık OTOMATİK
   modda olmalıdır. Değilse → DURUN, pano fotoğrafı + ekran görüntüsü
   gönderin.

---

## 7. Adım 4 — bükme

1. Makinenin hazır olduğundan emin olun: sahibi/işletici yakın, boru
   yerinde, bükme bölgesi boş.
2. Makine panosundaki fiziksel **START BENDING** tuşuna basın.
3. Makine, yüklediğiniz programı bükmeye başlar.
   İzleyin ve mümkünse bükmenin fotoğrafını/videoyu çekin.
4. Makine bükerken bilgisayarda HİÇBİR şeye dokunmayın.
   Kaydedici penceresini (CAPTURE) açık tutun.
5. Parça bitince (veya yaklaşık 60 saniye sonra): CAPTURE penceresine
   gidin → herhangi bir tuşa basın → bitmesini ve "Done!" demesini bekleyin.
   `nx102_capture.pcapng` dosyası oluşur.
6. Programı normal şekilde kapatın: ana ekran → **"Çıkış"**.
   Sonra CAPTURE penceresini kapatabilirsiniz.

---

## 8. Neleri geri gönderirsiniz (hepsi tek klasör/arşivde)

1. `field_log.txt` — ve `field_log.txt.1`, `.2`, `.3` dosyaları varsa
   bunların hepsini de gönderin.
2. `nx102_capture.pcapng` (dönüşüm başarısızsa `nx102_capture.etl` ve
   `env_info.txt` dosyalarını gönderin).
3. `env_info.txt` (CAPTURE.bat otomatik oluşturur).
4. Makinenin büktüğüne dair fotoğraf veya video.
5. Ekranların fotoğrafları (ana ekran, reçete sayfası, otomatik ekran) —
   mümkünse.
6. Kısa bir not: ne oldu, hangi adımda, neye tıkladınız.

---

## 9. Bir şeyler ters giderse

| Durum | Ne yapmalı |
|-------|------------|
| Ping çalışırken bağlantı yok (kırmızı gösterge) | Yükleme düğmelerine basmayın. Ekran görüntüsü + `field_log.txt` gönderin. Programı BİR KEZ yeniden başlatın (RUN_FIELD.bat). Tekrarlarsa → DURUN ve her şeyi gönderin. |
| Reçete yükleme hatası | DURUN. Yüklemeyi yinelemeyin. Hata ekran görüntüsü + `field_log.txt` gönderin. |
| START BENDING'den sonra makine bükmüyor | Başka hiçbir şeye basmayın. Pano fotoğrafı + ekran görüntüsü + `field_log.txt`. Gönderin. |
| Makine ESKİ programı büker (yüklediğinizı değil) | DURUN. Fotoğraf + `field_log.txt`. Gönderin. |
| Program kapandı / çöktü | `field_log.txt` gönderin (son satırlar son işlemi gösterir) + Windows sürümü (`winver`). Bir kez daha başlatabilirsiniz. |
| `field_log.txt` yok | Program dosyayı yazamadı: teslimat klasöründen başlatın (RUN_FIELD.bat) ve yazma izinlerini kontrol edin. |
| Kara ekran / asset hatası | exe'nin yanında `assets/` klasörü eksik — klasörü arşivden tamamen geri yükleyin. |
| CAPTURE.bat başlamıyor | Yönetici yetkisi sorunu — sağ tık → "Yönetici olarak çalıştır". Yine olmazsa hata penceresinin fotoğrafını gönderin. |

Genel kural: **önce günlük (log), sonra fotoğraf, sonra mesaj.**
Haberleşmeyi tekrar tekrar makineye yazarak asla "düzeltmeye" çalışmayın.

---

*Sürüm: TASK19, 2026-12-23. English version: INSTRUCTION_TECHNICIAN.md.*
