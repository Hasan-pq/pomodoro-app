# Pomodoro App

Basit, modern ve masaüstü odaklı bir **Pomodoro (Odak Zamanlayıcısı)** uygulaması.

Rust ve [gpui](https://github.com/rbong/gpui) ile yazılmıştır. Linux masaüstü ortamları için optimize edilmiş, bildirim destekli ve Türkçe arayüzüne sahiptir.

---

## Özellikler

- ⏱️ Pomodoro / Odak ve mola süreleri
- 🔔 Masaüstü bildirimleri (`notify-rust`)
- 📊 Kullanım istatistikleri ve görev takibi
- 🎨 Tema desteği (karanlık / açık)
- ⌨️ Klavye kısayolları
- 🇹🇷 Türkçe arayüz
- 🐧 Linux masaüstü entegrasyonu (`.desktop` kısayolu, simge, masaüstü kısayolu)

---

## Kurulum

### Yöntem 1: Kurulum scripti ile (önerilen)

```bash
git clone https://github.com/Hasan-pq/pomodoro-app.git
cd pomodoro-app
chmod +x install.sh
./install.sh
```

Kurulum sonrası uygulama menüsünüzde ve masaüstünüzde "Pomodoro" kısayolu oluşur.

### Yöntem 2: Cargo ile derleme

```bash
cargo build --release
./target/release/my-app
```

### Gereksinimler

- Rust (en son stabilized sürüm)
- X11 veya Wayland masaüstü ortamı
- `gtk3` / `libwebkit2gtk` gibi sistem bağımlılıkları (gpui gerektirdiği şekilde)

---

## Kullanım

Uygulamayı başlattıktan sonra:

1. Odak süresini ayarlayın ve başlatın.
2. Süre bittiğinde masaüstü bildirimi alırsınız.
3. Mola süresine geçiş yapıp dinlenebilirsiniz.
4. Geçmiş pomodoro oturumlarınızı istatistikler ekranında görüntüleyebilirsiniz.

---

## Teknoloji Yığını

| Bileşen | Kullanım |
|---------|----------|
| Dil | Rust (Edition 2024) |
| Arayüz | gpui 0.3 |
| Bildirimler | notify-rust |
| Dbus / sistem entegrasyonu | zbus |
| Tarih/saat | chrono |
| JSON / serileştirme | serde, serde_json |

---

## Ekran Görüntüleri

<img width="1920" height="1033" alt="image" src="https://github.com/user-attachments/assets/03bbebfa-298e-492d-8df2-d973920d681a" />
---

## Katkıda Bulunma

1. Bu depoyu fork'layın.
2. Yeni bir dal oluşturun: `git checkout -b ozellik/yenibirsey`
3. Değişikliklerinizi yapın ve commit atın: `git commit -m 'Yeni özellik eklendi'`
4. Dalınızı gönderin: `git push origin ozellik/yenibirsey`
5. Bir Pull Request açın.

---

## Lisans

Bu proje açık kaynaklıdır. Lütfen lisans bilgisini eklemek isterseniz `LICENSE` dosyası oluşturabilirsiniz.

---

**Geliştirici:** [Hasan-pq](https://github.com/Hasan-pq)
