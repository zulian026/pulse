<div align="center">

<img src="assets/icon-512.png" alt="Pulse logo" width="96" height="96">

# Pulse

**A native Linux system monitor and task manager — Rust + Tauri 2, no Electron, no npm.**

[![Rust](https://img.shields.io/badge/Rust-stable-orange?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white)](https://tauri.app/)
[![Platform](https://img.shields.io/badge/Platform-Linux-blue?logo=linux&logoColor=white)](#installation)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Version](https://img.shields.io/badge/Version-1.1.0-brightgreen)](CHANGELOG.md)
[![CI](https://github.com/zulian026/pulse/actions/workflows/ci.yml/badge.svg)](https://github.com/zulian026/pulse/actions/workflows/ci.yml)

[English](README.md) · [Bahasa Indonesia](README.id.md)

<img src="docs/screenshots/pulse-dark.png" alt="Pulse Processes page, dark theme, real process data" width="860">

</div>

Pulse is a desktop system monitor for Linux built with a Rust backend and a
dependency-free vanilla HTML/CSS/JS frontend rendered by the system
WebKitGTK. Every number comes from the real system — `/proc`, `/sys`,
`systemctl`, and `loginctl` — with no root privileges and no mock data. It is
developed and measured on a modest 2-core laptop with 6 GB of RAM, so it pays
attention to its own footprint: adaptive polling, cached `/proc` scans, and
in-place table rendering.

## Screenshots

Dark and light themes are both built in; the screenshot above shows the dark theme with real process data.

## Features

### Processes

- Processes grouped per application with real app icons (resolved from
  `.desktop` files and the icon theme), child count, main PID, status, and
  proportional CPU/memory bars; expand a group to see individual PIDs
- Sort by any column, search by name or PID (`Ctrl+K`), pause/resume live
  updates (1 s while focused, slower when unfocused, stopped while hidden)
- End process with a confirmation dialog (`SIGTERM` to the whole group) and
  a toast that only claims success once the processes are really gone;
  PID 1, Pulse itself, critical system processes, and other users'
  processes are protected
- Right-click menu: Suspend/Resume (`SIGSTOP`/`SIGCONT`), process priority
  (nice 0/10/19), copy PID or command line, open the executable's folder,
  process details, end process
- Run new task dialog that launches a command detached from Pulse and
  reports a missing command honestly

### Performance

- CPU, memory, disk, and network cards with live sparklines; click a card
  for a 60-second activity graph and per-metric statistics (processor name,
  cores, cache; memory and swap; disk device and space; network interface
  and up/down rates)
- **Thermals & power**: CPU temperature, GPU busy %, VRAM used/total, GPU
  temperature, battery level and charging state, NVMe temperature, and a
  60-second CPU/GPU temperature graph. Sensors are looked up by hwmon name;
  missing sensors show "—", never invented numbers. Temperatures turn
  orange at ≥ 85 °C and red at ≥ 92 °C
- Memory pressure (PSI) and swap/zram usage in the memory statistics
- Desktop alerts via `notify-send` when CPU temperature stays ≥ 90 °C or
  RAM stays ≥ 90 % for 30 seconds, with a 10-minute cooldown per alert type
  and a persistent toggle in the sidebar

### System pages

- **Startup apps** — autostart entries from `~/.config/autostart` and
  `/etc/xdg/autostart`, with a working enable/disable toggle that writes a
  user-level override instead of touching system files
- **Users** — signed-in sessions from `loginctl` with per-user CPU and
  memory aggregates
- **Services** — systemd services with PID, startup type, and
  Running/Stopped/Failed status (view-only; starting/stopping services
  needs root and is intentionally out of scope)

### Interface

- Dark and light themes, persistent in `~/.config/pulse/config.json`
- Fits a 1366×768 laptop screen; the process table scrolls without
  horizontal overflow

## Measured footprint

Measured on the development laptop (2-core AMD Athlon Silver 3050U, 6 GB
RAM, CachyOS, Wayland) with an isolated instance, after settling:

| Metric | Value |
| --- | --- |
| Binary size | 6.3 MB |
| CPU (focused, 1 s refresh) | ≈ 7.5 % of one core |
| Memory (PSS, all processes) | ≈ 266 MiB, dominated by WebKitGTK |

Pulse sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` (unless you already set it)
and `MALLOC_ARENA_MAX=2`, which measurably reduced WebKitGTK memory use on
the development machine.

## Download

Prebuilt Linux x86_64 binaries are on the
[Releases page](https://github.com/zulian026/pulse/releases). Download
`pulse-v1.1.0-linux-x86_64.tar.gz`, verify it with the included `.sha256`
file, then:

```sh
tar -xzf pulse-v1.1.0-linux-x86_64.tar.gz
cd pulse-v1.1.0-linux-x86_64
./install.sh
```

This installs Pulse for the current user only (no sudo). The binary was
built on CachyOS with glibc 2.44 and needs the WebKitGTK 4.1 and GTK 3
runtime libraries; on older distributions, build from source instead.

## Installation

Build from source:

### Prerequisites

- Rust (stable) and the Tauri CLI 2: `cargo install tauri-cli --version "^2"`
- System libraries: WebKitGTK 4.1 and GTK 3 development packages
  (e.g. on Debian/Ubuntu: `libwebkit2gtk-4.1-dev libgtk-3-dev
  librsvg2-dev libssl-dev build-essential`)
- Optional at runtime: `libnotify` (`notify-send`) for desktop alerts

### Build and install (no sudo)

```sh
git clone https://github.com/zulian026/pulse.git
cd pulse/src-tauri
export PATH="$HOME/.cargo/bin:$PATH"
cargo tauri build --no-bundle
install -Dm755 target/release/pulse ~/.local/bin/pulse
install -Dm644 ../assets/pulse.desktop ~/.local/share/applications/pulse.desktop
install -Dm644 ../assets/icon-512.png ~/.local/share/icons/hicolor/512x512/apps/pulse.png
```

Always build with `cargo tauri build`; a plain `cargo build` does not embed
the frontend and produces a window that tries to load a dev server.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+K` | Focus process search |
| `Esc` | Close menu/dialog, or clear search |
| `Enter` | Run the task in the Run new task dialog |
| Arrow keys | Navigate the right-click menu and its submenu |
| Double-click a row | Process details |

## Architecture

- `src-tauri/src/lib.rs` — the Rust backend: `/proc` and `/sys` parsing,
  process grouping, icon resolution, sensor readers, alert state machine,
  and Tauri commands. Privileged operations (signals, renice, spawning)
  live here, never in the frontend.
- `ui/index.html` — the whole frontend: vanilla HTML/CSS/JS, no npm
  packages, no CDN assets, charts drawn on canvas.
- `tests/menu-harness.mjs` — a headless-Chrome click harness with a mocked
  Tauri invoke layer that exercises menus, dialogs, and toggles.

## Honest limitations

- **Per-process network usage is not shown** (the column displays "—").
  Linux does not expose it without eBPF or root, and Pulse does not invent
  numbers.
- Per-process disk I/O comes from `/proc/[pid]/io`; processes owned by
  other users may be unreadable and show "—".
- Services are view-only (start/stop would need root).
- Renice follows system permissions; if the kernel refuses a priority
  change, Pulse shows the real error.
- Linux only. The UI labels are in English.

## Roadmap

- v1.2: longer history ranges (15 min / 1 h) with CSV export, battery
  health and power draw, a process watchlist with alerts, per-core CPU and
  Wi-Fi signal details
- Explore per-process network accounting via eBPF (needs a privilege story
  that does not compromise the no-root design)

## Development

```sh
cd src-tauri && cargo test          # backend unit tests
node tests/menu-harness.mjs         # UI click harness (needs Chrome/Chromium)
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.

## License

[MIT](LICENSE) © 2026 Zulian Alhisyam
