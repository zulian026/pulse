# Contributing to Pulse

Thanks for your interest in Pulse. Issues and pull requests are welcome.

## Development setup

Follow the prerequisites in [README.md](README.md#installation), then:

```sh
git clone https://github.com/zulian026/pulse.git
cd pulse/src-tauri
export PATH="$HOME/.cargo/bin:$PATH"
cargo tauri dev        # or: cargo tauri build --no-bundle
```

Always build with `cargo tauri build`; a plain `cargo build` does not embed
the frontend.

## Before submitting

Run the same checks as CI:

```sh
cd src-tauri && cargo test --lib
node tests/menu-harness.mjs
```

The harness needs Chrome/Chromium (`CHROME=/path/to/chrome` to override).

## Guidelines

- Keep the frontend dependency-free: vanilla HTML/CSS/JS in
  `ui/index.html`, no npm packages, no CDN assets. New privileged
  operations belong in Rust Tauri commands.
- Never invent system numbers. If a value cannot be read without root
  (for example per-process network usage), display "—" and say why.
- Destructive or disruptive process actions must keep the existing
  protections (PID 1, Pulse itself, critical processes, other users'
  processes) and report per-process failures honestly. Test them only
  against dummy processes you spawned yourself.
- Menus and dialogs need a harness check that clicks them and asserts the
  visible result. A screenshot alone does not prove a control works.
- Do not add timers that wake when there is no work; polling stops when
  the window is hidden or a menu/dialog is open, and slows when unfocused.
- Sensor readers must resolve hwmon devices by name, not by `hwmonN`
  index, and tolerate missing files.
