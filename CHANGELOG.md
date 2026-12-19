# Changelog

All notable changes to Pulse are documented here. Version 1.1.0 is the
first public release on GitHub; 1.0.0 was developed locally and is
summarized from the project notes.

## [1.1.0] - 2026-12-19

### Added
- Thermals & power section on the Performance page: CPU temperature, GPU
  busy % and VRAM, GPU temperature, battery level and charging state, NVMe
  temperature, and a 60-second CPU/GPU temperature graph. Sensors are
  resolved by hwmon name; missing sensors show "—".
- Memory pressure (PSI) and swap/zram usage in the memory statistics.
- Desktop alerts via `notify-send` for sustained CPU temperature ≥ 90 °C
  or RAM ≥ 90 % (30 seconds, 10-minute cooldown per type), with a
  persistent Alerts toggle in the sidebar.
- Right-click process menu: Suspend/Resume, priority (nice 0/10/19), copy
  PID/command, open file location, process details, end process — with
  protection for PID 1, Pulse itself, critical processes, and other
  users' processes.

### Changed
- Lower self-footprint: cached `/proc` scans (exe/cmdline per
  pid+starttime, fd counts every 5 snapshots, cached disk usage),
  in-place table rendering, and adaptive polling (1 s focused, 4 s
  unfocused, stopped while hidden or while a menu/dialog is open).
  Measured CPU use dropped from ≈ 8.8 % to ≈ 7.5 % of one core.

### Fixed
- Performance graph only filled about 62 % of its box width.

## [1.0.0] - 2026-12-19

### Added
- Initial release: Processes page with per-application grouping, real app
  icons, sorting, search (`Ctrl+K`), pause/resume, expandable child
  processes, end-process confirmation, run-new-task dialog, and process
  details.
- Performance page with CPU/memory/disk/network cards, sparklines, and a
  60-second activity graph per metric.
- Startup apps page with a working enable/disable toggle, Users page from
  `loginctl`, and a view-only systemd Services page.
- Persistent dark/light themes.
