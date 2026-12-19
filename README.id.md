<div align="center">

<img src="assets/icon-512.png" alt="Logo Pulse" width="96" height="96">

# Pulse

**System monitor dan task manager native Linux — Rust + Tauri 2, tanpa Electron, tanpa npm.**

[![Rust](https://img.shields.io/badge/Rust-stable-orange?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white)](https://tauri.app/)
[![Platform](https://img.shields.io/badge/Platform-Linux-blue?logo=linux&logoColor=white)](#instalasi)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Version](https://img.shields.io/badge/Version-1.1.0-brightgreen)](CHANGELOG.md)
[![CI](https://github.com/zulian026/pulse/actions/workflows/ci.yml/badge.svg)](https://github.com/zulian026/pulse/actions/workflows/ci.yml)

[English](README.md) · [Bahasa Indonesia](README.id.md)

<img src="docs/screenshots/pulse-dark.png" alt="Halaman Processes Pulse, tema gelap, data proses nyata" width="860">

</div>

Pulse adalah system monitor desktop untuk Linux dengan backend Rust dan
frontend vanilla HTML/CSS/JS tanpa dependensi, dirender oleh WebKitGTK
sistem. Semua angka berasal dari sistem nyata — `/proc`, `/sys`,
`systemctl`, dan `loginctl` — tanpa hak root dan tanpa data mock. Pulse
dikembangkan dan diukur di laptop sederhana 2 core dengan RAM 6 GB, jadi
ia memperhatikan pemakaian sumber dayanya sendiri: polling adaptif, cache
pemindaian `/proc`, dan render tabel in-place.

## Tangkapan layar

Tema gelap dan terang sama-sama tersedia; tangkapan layar di atas menunjukkan tema gelap dengan data proses nyata.

## Fitur

### Processes

- Proses tergrup per aplikasi dengan ikon asli (dari file `.desktop` dan
  tema ikon), jumlah proses anak, PID utama, status, dan bar CPU/memory
  proporsional; grup bisa di-expand untuk melihat PID satu per satu
- Sortir per kolom, pencarian nama/PID (`Ctrl+K`), pause/resume pembaruan
  live (1 detik saat fokus, melambat saat tidak fokus, berhenti saat
  jendela tersembunyi)
- End process dengan dialog konfirmasi (`SIGTERM` ke seluruh grup) dan
  toast yang hanya mengaku berhasil bila prosesnya benar-benar berhenti;
  PID 1, Pulse sendiri, proses sistem kritis, dan proses user lain
  dilindungi
- Menu klik kanan: Suspend/Resume (`SIGSTOP`/`SIGCONT`), prioritas proses
  (nice 0/10/19), salin PID atau perintah, buka folder executable, detail
  proses, end process
- Dialog Run new task yang menjalankan perintah terpisah dari Pulse dan
  melaporkan perintah yang tidak ditemukan apa adanya

### Performance

- Kartu CPU, memory, disk, dan network dengan sparkline live; klik kartu
  untuk grafik aktivitas 60 detik dan statistik per metrik (nama prosesor,
  core, cache; memory dan swap; device dan ruang disk; interface network
  dan laju unduh/unggah)
- **Thermals & power**: suhu CPU, GPU busy %, VRAM terpakai/total, suhu
  GPU, level baterai dan status pengisian, suhu NVMe, dan grafik suhu
  CPU/GPU 60 detik. Sensor dicari berdasarkan nama hwmon; sensor yang
  tidak ada tampil "—", tidak dikarang. Suhu berubah oranye di ≥ 85 °C
  dan merah di ≥ 92 °C
- Tekanan memori (PSI) dan pemakaian swap/zram di statistik memory
- Peringatan desktop via `notify-send` bila suhu CPU bertahan ≥ 90 °C
  atau RAM bertahan ≥ 90 % selama 30 detik, dengan cooldown 10 menit per
  jenis peringatan dan toggle persisten di sidebar

### Halaman sistem

- **Startup apps** — entri autostart dari `~/.config/autostart` dan
  `/etc/xdg/autostart`, dengan toggle enable/disable yang benar-benar
  bekerja lewat salinan level user, tanpa menyentuh file sistem
- **Users** — sesi login dari `loginctl` dengan agregat CPU dan memory
  per user
- **Services** — layanan systemd dengan PID, tipe startup, dan status
  Running/Stopped/Failed (hanya tampil; start/stop layanan butuh root dan
  sengaja di luar cakupan)

### Antarmuka

- Tema gelap dan terang, persisten di `~/.config/pulse/config.json`
- Pas di layar laptop 1366×768; tabel proses bisa di-scroll tanpa overflow
  horizontal

## Pemakaian sumber daya terukur

Diukur di laptop pengembangan (AMD Athlon Silver 3050U 2 core, RAM 6 GB,
CachyOS, Wayland) dengan instance terisolasi setelah settle:

| Metrik | Nilai |
| --- | --- |
| Ukuran binary | 6,3 MB |
| CPU (fokus, refresh 1 detik) | ± 7,5 % satu core |
| Memory (PSS, semua proses) | ± 266 MiB, didominasi WebKitGTK |

Pulse mengatur `WEBKIT_DISABLE_DMABUF_RENDERER=1` (kecuali bila sudah kamu
atur sendiri) dan `MALLOC_ARENA_MAX=2`, yang terbukti mengurangi pemakaian
memori WebKitGTK di mesin pengembangan.

## Unduh

Binary Linux x86_64 siap pakai ada di
[halaman Releases](https://github.com/zulian026/pulse/releases). Unduh
`pulse-v1.1.0-linux-x86_64.tar.gz`, verifikasi dengan file `.sha256` yang
menyertainya, lalu:

```sh
tar -xzf pulse-v1.1.0-linux-x86_64.tar.gz
cd pulse-v1.1.0-linux-x86_64
./install.sh
```

Ini memasang Pulse untuk user saat ini saja (tanpa sudo). Binary dibangun
di CachyOS dengan glibc 2.44 dan butuh library runtime WebKitGTK 4.1 dan
GTK 3; di distro yang lebih lama, bangun dari source saja.

## Instalasi

Bangun dari source:

### Prasyarat

- Rust (stable) dan Tauri CLI 2: `cargo install tauri-cli --version "^2"`
- Library sistem: paket development WebKitGTK 4.1 dan GTK 3
  (mis. di Debian/Ubuntu: `libwebkit2gtk-4.1-dev libgtk-3-dev
  librsvg2-dev libssl-dev build-essential`)
- Opsional saat runtime: `libnotify` (`notify-send`) untuk peringatan
  desktop

### Bangun dan pasang (tanpa sudo)

```sh
git clone https://github.com/zulian026/pulse.git
cd pulse/src-tauri
export PATH="$HOME/.cargo/bin:$PATH"
cargo tauri build --no-bundle
install -Dm755 target/release/pulse ~/.local/bin/pulse
install -Dm644 ../assets/pulse.desktop ~/.local/share/applications/pulse.desktop
install -Dm644 ../assets/icon-512.png ~/.local/share/icons/hicolor/512x512/apps/pulse.png
```

Selalu bangun dengan `cargo tauri build`; `cargo build` biasa tidak
menyematkan frontend dan menghasilkan jendela yang mencoba memuat dev
server.

## Pintasan keyboard

| Pintasan | Aksi |
| --- | --- |
| `Ctrl+K` | Fokus pencarian proses |
| `Esc` | Tutup menu/dialog, atau bersihkan pencarian |
| `Enter` | Jalankan task di dialog Run new task |
| Tombol panah | Navigasi menu klik kanan dan submenunya |
| Klik dua kali baris | Detail proses |

## Arsitektur

- `src-tauri/src/lib.rs` — backend Rust: parser `/proc` dan `/sys`,
  pengelompokan proses, resolusi ikon, pembaca sensor, state machine
  peringatan, dan perintah Tauri. Operasi berprivilege (sinyal, renice,
  spawn) ada di sini, tidak pernah di frontend.
- `ui/index.html` — seluruh frontend: vanilla HTML/CSS/JS, tanpa paket
  npm, tanpa aset CDN, grafik digambar di canvas.
- `tests/menu-harness.mjs` — harness klik headless Chrome dengan mock
  lapisan invoke Tauri yang menguji menu, dialog, dan toggle.

## Batasan jujur

- **Pemakaian network per proses tidak ditampilkan** (kolomnya "—").
  Linux tidak menyediakannya tanpa eBPF atau root, dan Pulse tidak
  mengarang angka.
- Disk I/O per proses berasal dari `/proc/[pid]/io`; proses milik user
  lain mungkin tidak terbaca dan tampil "—".
- Services hanya tampil (start/stop butuh root).
- Renice mengikuti izin sistem; bila kernel menolak perubahan prioritas,
  Pulse menampilkan error aslinya.
- Hanya Linux. Label UI berbahasa Inggris.

## Roadmap

- v1.2: rentang riwayat lebih panjang (15 menit / 1 jam) dengan ekspor
  CSV, kesehatan baterai dan daya, watchlist proses dengan peringatan,
  detail CPU per core dan sinyal Wi-Fi
- Menjelajahi pencatatan network per proses via eBPF (butuh skema
  privilege yang tidak mengorbankan desain tanpa root)

## Pengembangan

```sh
cd src-tauri && cargo test          # unit test backend
node tests/menu-harness.mjs         # harness klik UI (butuh Chrome/Chromium)
```

Lihat [CONTRIBUTING.md](CONTRIBUTING.md) untuk panduannya.

## Lisensi

[MIT](LICENSE) © 2026 Zulian Alhisyam
