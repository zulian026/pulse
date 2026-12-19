use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

// ---------- helpers ----------
pub fn fmt_uptime(secs: u64) -> String {
    let d = secs / 86400;
    let h = (secs % 86400) / 3600;
    let m = (secs % 3600) / 60;
    if d > 0 { format!("{}d {:02}h {:02}m", d, h, m) }
    else if h > 0 { format!("{}h {:02}m", h, m) }
    else { format!("{}m", m) }
}
fn home() -> PathBuf { PathBuf::from(std::env::var("HOME").unwrap_or_default()) }
fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config")).join("pulse")
}
fn b64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for c in data.chunks(3) {
        let n = ((c[0] as u32) << 16) | ((*c.get(1).unwrap_or(&0) as u32) << 8) | (*c.get(2).unwrap_or(&0) as u32);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

// ---------- /proc parsing ----------
#[derive(Clone, Debug)]
pub struct ProcStat {
    pub pid: i32, pub comm: String, pub state: char, pub ppid: i32,
    pub utime: u64, pub stime: u64, pub threads: u64, pub rss_pages: i64,
    pub nice: i64, pub starttime: u64,
}
pub fn parse_proc_stat(text: &str) -> Option<ProcStat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let pid: i32 = text[..open].trim().parse().ok()?;
    let comm = text[open + 1..close].to_string();
    let f: Vec<&str> = text[close + 1..].split_whitespace().collect();
    // f[0]=state(3) f[1]=ppid(4) f[11]=utime(14) f[12]=stime(15) f[16]=nice(19)
    // f[17]=threads(20) f[19]=starttime(22) f[21]=rss(24)
    if f.len() < 22 { return None; }
    Some(ProcStat {
        pid, comm,
        state: f[0].chars().next()?,
        ppid: f[1].parse().unwrap_or(0),
        utime: f[11].parse().unwrap_or(0),
        stime: f[12].parse().unwrap_or(0),
        threads: f[17].parse().unwrap_or(0),
        rss_pages: f[21].parse().unwrap_or(0),
        nice: f[16].parse().unwrap_or(0),
        starttime: f[19].parse().unwrap_or(0),
    })
}
pub fn parse_cpu_line(text: &str) -> Option<(u64, u64)> {
    for line in text.lines() {
        if line.starts_with("cpu ") {
            let v: Vec<u64> = line[4..].split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if v.len() >= 5 {
                let idle = v[3] + v[4];
                return Some((v.iter().sum(), idle));
            }
        }
    }
    None
}
pub fn parse_meminfo(text: &str) -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for line in text.lines() {
        if let Some((k, rest)) = line.split_once(':') {
            if let Some(n) = rest.split_whitespace().next().and_then(|x| x.parse::<u64>().ok()) {
                m.insert(k.to_string(), n * 1024); // kB -> bytes
            }
        }
    }
    m
}
pub fn parse_net_dev(text: &str) -> Vec<(String, u64, u64)> {
    let mut out = Vec::new();
    for line in text.lines().skip(2) {
        if let Some((name, rest)) = line.split_once(':') {
            let f: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if f.len() >= 9 { out.push((name.trim().to_string(), f[0], f[8])); }
        }
    }
    out
}
// ---------- sensors / pressure ----------
pub fn parse_pressure_some_avg10(text: &str) -> Option<f64> {
    for line in text.lines() {
        if line.starts_with("some") {
            for tok in line.split_whitespace() {
                if let Some(v) = tok.strip_prefix("avg10=") { return v.parse().ok(); }
            }
        }
    }
    None
}
pub fn parse_temp_milli(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().map(|v| v / 1000.0)
}
fn read_temp(path: &Option<PathBuf>) -> Option<f64> {
    path.as_ref().and_then(|p| fs::read_to_string(p).ok())
        .and_then(|t| parse_temp_milli(&t))
        .map(|v| (v * 10.0).round() / 10.0)
}
struct SensorPaths {
    cpu_temp: Option<PathBuf>, gpu_temp: Option<PathBuf>, nvme_temp: Option<PathBuf>,
    gpu_dir: Option<PathBuf>, battery: Option<PathBuf>, ac: Option<PathBuf>,
}
fn sensor_paths() -> &'static SensorPaths {
    static P: OnceLock<SensorPaths> = OnceLock::new();
    P.get_or_init(|| {
        // hwmon: cari by name, bukan nomor hwmonN yang bisa berubah
        let find_hwmon = |want: &str, label: &str| -> Option<PathBuf> {
            let rd = fs::read_dir("/sys/class/hwmon").ok()?;
            for e in rd.flatten() {
                let dir = e.path();
                if fs::read_to_string(dir.join("name")).map(|s| s.trim() != want).unwrap_or(true) { continue; }
                // cari tempN_label yang cocok, fallback temp1_input
                if let Ok(files) = fs::read_dir(&dir) {
                    for f in files.flatten() {
                        let n = f.file_name().to_string_lossy().to_string();
                        if n.starts_with("temp") && n.ends_with("_label")
                            && fs::read_to_string(f.path()).map(|s| s.trim() == label).unwrap_or(false) {
                            return Some(dir.join(n.replace("_label", "_input")));
                        }
                    }
                }
                let t1 = dir.join("temp1_input");
                if t1.exists() { return Some(t1); }
            }
            None
        };
        let gpu_dir = fs::read_dir("/sys/class/drm").ok().and_then(|rd| {
            rd.flatten().map(|e| e.path().join("device"))
                .find(|d| d.join("gpu_busy_percent").exists())
        });
        let (mut battery, mut ac) = (None, None);
        if let Ok(rd) = fs::read_dir("/sys/class/power_supply") {
            for e in rd.flatten() {
                match fs::read_to_string(e.path().join("type")).unwrap_or_default().trim() {
                    "Battery" => battery = Some(e.path()),
                    "Mains" => ac = Some(e.path()),
                    _ => {}
                }
            }
        }
        SensorPaths {
            cpu_temp: find_hwmon("k10temp", "Tctl").or_else(|| find_hwmon("coretemp", "Package id 0")),
            gpu_temp: find_hwmon("amdgpu", "edge"),
            nvme_temp: find_hwmon("nvme", "Composite"),
            gpu_dir, battery, ac,
        }
    })
}
#[derive(Serialize, Clone, Default)]
struct Sensors {
    cpu_temp: Option<f64>, gpu_temp: Option<f64>, nvme_temp: Option<f64>,
    gpu_busy: Option<f64>, vram_used: Option<u64>, vram_total: Option<u64>,
    battery_pct: Option<f64>, battery_status: Option<String>, ac_online: Option<bool>,
    psi_mem: Option<f64>,
}
fn read_sensors() -> Sensors {
    let p = sensor_paths();
    let read_u64 = |path: PathBuf| fs::read_to_string(path).ok()
        .and_then(|t| t.trim().parse::<u64>().ok());
    Sensors {
        cpu_temp: read_temp(&p.cpu_temp),
        gpu_temp: read_temp(&p.gpu_temp),
        nvme_temp: read_temp(&p.nvme_temp),
        gpu_busy: p.gpu_dir.as_ref().and_then(|d| read_u64(d.join("gpu_busy_percent"))).map(|v| v as f64),
        vram_used: p.gpu_dir.as_ref().and_then(|d| read_u64(d.join("mem_info_vram_used"))),
        vram_total: p.gpu_dir.as_ref().and_then(|d| read_u64(d.join("mem_info_vram_total"))),
        battery_pct: p.battery.as_ref().and_then(|d| read_u64(d.join("capacity"))).map(|v| v as f64),
        battery_status: p.battery.as_ref()
            .and_then(|d| fs::read_to_string(d.join("status")).ok())
            .map(|s| s.trim().to_string()),
        ac_online: p.ac.as_ref().and_then(|d| read_u64(d.join("online"))).map(|v| v == 1),
        psi_mem: fs::read_to_string("/proc/pressure/memory").ok()
            .and_then(|t| parse_pressure_some_avg10(&t)),
    }
}

// ---------- alerts (state machine murni, waktu disuntik) ----------
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AlertKind { CpuTemp, Ram }
#[derive(Default)]
pub struct AlertState {
    cpu_since: Option<u64>, ram_since: Option<u64>,
    cpu_last: Option<u64>, ram_last: Option<u64>,
}
pub const ALERT_SUSTAIN_SECS: u64 = 30;
pub const ALERT_COOLDOWN_SECS: u64 = 600;
impl AlertState {
    pub fn evaluate(&mut self, now: u64, cpu_temp: Option<f64>, ram_pct: f64, enabled: bool)
        -> Vec<AlertKind> {
        let mut fired = Vec::new();
        let check = |hot: bool, since: &mut Option<u64>, last: &mut Option<u64>| -> bool {
            if !hot { *since = None; return false; }
            let start = *since.get_or_insert(now);
            if now.saturating_sub(start) < ALERT_SUSTAIN_SECS { return false; }
            if let Some(l) = *last { if now.saturating_sub(l) < ALERT_COOLDOWN_SECS { return false; } }
            *last = Some(now);
            true
        };
        if check(cpu_temp.map(|t| t >= 90.0).unwrap_or(false), &mut self.cpu_since, &mut self.cpu_last) {
            fired.push(AlertKind::CpuTemp);
        }
        if check(ram_pct >= 90.0, &mut self.ram_since, &mut self.ram_last) {
            fired.push(AlertKind::Ram);
        }
        if !enabled { fired.clear(); }
        fired
    }
}
fn alert_state() -> &'static Mutex<AlertState> {
    static S: OnceLock<Mutex<AlertState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(AlertState::default()))
}
fn maybe_notify(sensors: &Sensors, ram_pct: f64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let fired = alert_state().lock().unwrap()
        .evaluate(now, sensors.cpu_temp, ram_pct, read_config().alerts);
    for kind in fired {
        let (title, body) = match kind {
            AlertKind::CpuTemp => ("Pulse: CPU temperature high",
                format!("CPU at {:.0}°C for {} seconds.", sensors.cpu_temp.unwrap_or(0.0), ALERT_SUSTAIN_SECS)),
            AlertKind::Ram => ("Pulse: memory pressure high",
                format!("RAM at {:.0}% for {} seconds.", ram_pct, ALERT_SUSTAIN_SECS)),
        };
        let _ = Command::new("notify-send")
            .args(["-a", "Pulse", "-u", "critical", title, &body])
            .stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
}

// ---------- config ----------
#[derive(Serialize, Clone)]
struct Config { theme: String, alerts: bool }
fn read_config() -> Config {
    let text = fs::read_to_string(config_dir().join("config.json")).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    Config {
        theme: if v["theme"] == "light" { "light".into() } else { "dark".into() },
        alerts: v["alerts"].as_bool().unwrap_or(true),
    }
}
fn write_config(cfg: &Config) {
    let dir = config_dir();
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(dir.join("config.json"),
        format!("{{\"theme\":\"{}\",\"alerts\":{}}}\n", cfg.theme, cfg.alerts));
}
#[tauri::command]
fn get_config() -> Config { read_config() }
#[tauri::command]
fn set_alerts(enabled: bool) {
    let mut cfg = read_config();
    cfg.alerts = enabled;
    write_config(&cfg);
}

pub fn group_key(exe_base: &str, comm: &str) -> String {
    let raw = if !exe_base.is_empty() { exe_base } else { comm };
    let mut k = raw.to_lowercase();
    // kernel threads: kworker/0:1H, migration/0, etc.
    if exe_base.is_empty() && (k.contains('/') || k.starts_with("kworker") || k.starts_with("ksoftirqd")
        || k.starts_with("migration") || k.starts_with("rcu") || k.starts_with("idle_inject")) {
        return "kernel-threads".into();
    }
    for suf in [".bin", "-bin"] { if k.ends_with(suf) { k.truncate(k.len() - suf.len()); } }
    k
}
pub fn pretty_name(key: &str, desktop: &HashMap<String, (String, String)>) -> String {
    if let Some((name, _)) = desktop.get(key) { return name.clone(); }
    match key {
        "kernel-threads" => "Kernel threads".into(),
        "systemd" => "systemd".into(),
        "webkitwebprocess" => "WebKit Web Process".into(),
        "webkitnetworkprocess" => "WebKit Network".into(),
        "power-profiles-daemon" => "Power Profiles".into(),
        "xdg-desktop-portal" => "Desktop Portal".into(),
        "pipewire" => "PipeWire".into(),
        "wireplumber" => "WirePlumber".into(),
        _ => {
            let mut s = key.replace(['-', '_'], " ");
            if let Some(c) = s.get_mut(0..1) { c.make_ascii_uppercase(); }
            s
        }
    }
}

// ---------- desktop entries / icons ----------
fn parse_desktop_text(text: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') { in_entry = line == "[Desktop Entry]"; continue; }
        if in_entry {
            if let Some((k, v)) = line.split_once('=') {
                m.entry(k.trim().to_string()).or_insert_with(|| v.trim().to_string());
            }
        }
    }
    m
}
fn exec_basename(exec: &str) -> String {
    let first = exec.split_whitespace().find(|t| !t.contains('=') || t.starts_with('/'))
        .unwrap_or("");
    let base = Path::new(first.trim_matches('"')).file_name()
        .map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    base
}
fn desktop_map() -> &'static HashMap<String, (String, String)> {
    static MAP: OnceLock<HashMap<String, (String, String)>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = HashMap::new();
        for dir in [PathBuf::from("/usr/share/applications"),
                    PathBuf::from("/usr/local/share/applications"),
                    home().join(".local/share/applications")] {
            if let Ok(rd) = fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().map(|x| x != "desktop").unwrap_or(true) { continue; }
                    if let Ok(text) = fs::read_to_string(&p) {
                        let d = parse_desktop_text(&text);
                        let (Some(name), Some(exec)) = (d.get("Name"), d.get("Exec")) else { continue };
                        let icon = d.get("Icon").cloned().unwrap_or_default();
                        let base = exec_basename(exec);
                        if !base.is_empty() { m.entry(base).or_insert_with(|| (name.clone(), icon.clone())); }
                        if let Some(wm) = d.get("StartupWMClass") {
                            m.entry(wm.to_lowercase()).or_insert_with(|| (name.clone(), icon.clone()));
                        }
                        if let Some(stem) = p.file_stem() {
                            m.entry(stem.to_string_lossy().to_lowercase())
                                .or_insert_with(|| (name.clone(), icon));
                        }
                    }
                }
            }
        }
        m
    })
}
fn resolve_icon(icon: &str) -> Option<String> {
    if icon.is_empty() { return None; }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if icon.starts_with('/') {
        candidates.push(PathBuf::from(icon));
    } else {
        for size in ["48x48", "64x64", "32x32", "128x128", "256x256", "24x24"] {
            candidates.push(PathBuf::from(format!("/usr/share/icons/hicolor/{}/apps/{}.png", size, icon)));
        }
        candidates.push(PathBuf::from(format!("/usr/share/icons/hicolor/scalable/apps/{}.svg", icon)));
        candidates.push(PathBuf::from(format!("/usr/share/pixmaps/{}.png", icon)));
        candidates.push(PathBuf::from(format!("/usr/share/pixmaps/{}.svg", icon)));
        candidates.push(home().join(format!(".local/share/icons/hicolor/48x48/apps/{}.png", icon)));
    }
    for c in candidates {
        if let Ok(data) = fs::read(&c) {
            if data.is_empty() || data.len() > 300_000 { continue; }
            let mime = if c.extension().map(|x| x == "svg").unwrap_or(false) { "image/svg+xml" } else { "image/png" };
            return Some(format!("data:{};base64,{}", mime, b64(&data)));
        }
    }
    None
}
#[tauri::command]
fn get_icons(names: Vec<String>) -> HashMap<String, String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut out = HashMap::new();
    let mut guard = cache.lock().unwrap();
    for n in names {
        let v = guard.entry(n.clone()).or_insert_with(|| resolve_icon(&n)).clone();
        if let Some(uri) = v { out.insert(n, uri); }
    }
    out
}

// ---------- snapshot ----------
#[derive(Serialize, Clone)]
struct Child { pid: i32, name: String, status: String, cpu: f64, mem: u64, disk: Option<f64>,
    exe: String, nice: i64, cmd: String, own: bool }
#[derive(Serialize, Clone)]
struct Group {
    key: String, name: String, count: usize, pid: i32, status: String,
    cpu: f64, mem: u64, disk: Option<f64>, icon: String, exe: String,
    protected: bool, nice: i64, cmd: String, own: bool, children: Vec<Child>,
}
#[derive(Serialize)]
struct Snapshot {
    cpu_pct: f64, cpu_ghz: f64, mem_pct: f64, mem_used: u64, mem_total: u64,
    mem_avail: u64, swap_used: u64, swap_total: u64,
    disk_pct: f64, disk_used: u64, disk_total: u64, disk_free: u64, disk_label: String,
    net_mbps: f64, net_down: f64, net_up: f64, net_label: String, net_iface: String,
    groups: Vec<Group>, total_processes: usize, total_threads: u64, total_handles: u64,
    uptime: String, hostname: String, cpu_name: String, cores: u32, logical: u32, l3: String,
    sensors: Sensors,
}
struct Prev {
    at: Instant, cpu: (u64, u64), net: HashMap<String, (u64, u64)>,
    proc_ticks: HashMap<i32, u64>, proc_io: HashMap<i32, u64>,
    user_agg: HashMap<u32, (f64, u64)>, running: HashMap<String, u64>,
}
fn prev_state() -> &'static Mutex<Option<Prev>> {
    static S: OnceLock<Mutex<Option<Prev>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}
fn cpu_info() -> (String, u32, u32, String) {
    static INFO: OnceLock<(String, u32, u32, String)> = OnceLock::new();
    INFO.get_or_init(|| {
        let text = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let mut name = String::new(); let mut logical = 0u32; let mut cache = String::new();
        let mut core_ids = std::collections::HashSet::new();
        let mut phys = String::new();
        for line in text.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let (k, v) = (k.trim(), v.trim());
                match k {
                    "model name" if name.is_empty() => name = v.to_string(),
                    "processor" => logical += 1,
                    "cache size" if cache.is_empty() => {
                        // e.g. "1024 KB" per core; show as-is (L2/L3 varies)
                        cache = v.replace(" KB", " KB");
                    }
                    "physical id" => phys = v.to_string(),
                    "core id" => { core_ids.insert(format!("{}-{}", phys, v)); }
                    _ => {}
                }
            }
        }
        // L3 from sysfs if present
        let mut l3 = String::new();
        for i in 0..8 {
            let p = format!("/sys/devices/system/cpu/cpu0/cache/index{}/", i);
            if fs::read_to_string(format!("{}level", p)).map(|s| s.trim() == "3").unwrap_or(false) {
                if let Ok(sz) = fs::read_to_string(format!("{}size", p)) { l3 = sz.trim().to_string(); }
            }
        }
        if l3.is_empty() { l3 = if cache.is_empty() { "—".into() } else { cache }; }
        let cores = if core_ids.is_empty() { logical } else { core_ids.len() as u32 };
        (if name.is_empty() { "CPU".into() } else { name }, cores, logical.max(1), l3)
    }).clone()
}
fn disk_info() -> (f64, u64, u64, u64, String) {
    // cache 10 dtk: jangan fork df tiap detik
    static CACHE: OnceLock<Mutex<Option<(Instant, (f64, u64, u64, u64, String))>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Some((at, v)) = cache.lock().unwrap().as_ref() {
        if at.elapsed() < Duration::from_secs(10) { return v.clone(); }
    }
    let v = disk_info_uncached();
    *cache.lock().unwrap() = Some((Instant::now(), v.clone()));
    v
}
fn disk_info_uncached() -> (f64, u64, u64, u64, String) {
    // statvfs via df -kP / (portable, no libc dep)
    let mut pct = 0.0; let mut used = 0u64; let mut total = 0u64; let mut free = 0u64;
    if let Ok(out) = Command::new("df").args(["-kP", "/"]).output() {
        let s = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = s.lines().nth(1) {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() >= 5 {
                total = f[1].parse::<u64>().unwrap_or(0) * 1024;
                used = f[2].parse::<u64>().unwrap_or(0) * 1024;
                free = f[3].parse::<u64>().unwrap_or(0) * 1024;
                if total > 0 { pct = used as f64 / total as f64 * 100.0; }
            }
        }
    }
    // root device label from /proc/mounts
    let mut label = "Disk".to_string();
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() >= 2 && f[1] == "/" {
                let dev = f[0];
                label = if dev.contains("nvme") { "NVMe SSD".into() }
                    else if dev.contains("/dev/sd") { "SATA Disk".into() }
                    else if dev.contains("mmcblk") { "eMMC".into() }
                    else { dev.rsplit('/').next().unwrap_or(dev).to_string() };
            }
        }
    }
    (pct, used, total, free, label)
}
fn status_label(state: char) -> &'static str {
    match state { 'R' => "Running", 'Z' => "Zombie", 'T' | 't' => "Suspended", _ => "Sleeping" }
}
fn own_uid() -> u32 {
    static UID: OnceLock<u32> = OnceLock::new();
    *UID.get_or_init(|| {
        use std::os::unix::fs::MetadataExt;
        fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0)
    })
}
fn round2(v: f64) -> f64 { (v * 100.0).round() / 100.0 }
const PROTECTED: &[&str] = &["systemd", "init", "kernel-threads", "dbus-daemon", "systemd-journal",
    "systemd-udevd", "systemd-logind", "systemd-resolved", "networkmanager", "pulse"];

#[tauri::command]
fn get_snapshot() -> Snapshot {
    let now = Instant::now();
    let logical = cpu_info().2.max(1) as f64;
    // CPU total
    let cpu_now = parse_cpu_line(&fs::read_to_string("/proc/stat").unwrap_or_default()).unwrap_or((0, 0));
    // net
    let net_now: HashMap<String, (u64, u64)> = parse_net_dev(&fs::read_to_string("/proc/net/dev").unwrap_or_default())
        .into_iter().filter(|(n, _, _)| n != "lo").map(|(n, rx, tx)| (n, (rx, tx))).collect();
    // memory
    let mem = parse_meminfo(&fs::read_to_string("/proc/meminfo").unwrap_or_default());
    let mem_total = *mem.get("MemTotal").unwrap_or(&0);
    let mem_avail = *mem.get("MemAvailable").unwrap_or(&0);
    let mem_used = mem_total.saturating_sub(mem_avail);
    let swap_total = *mem.get("SwapTotal").unwrap_or(&0);
    let swap_used = swap_total.saturating_sub(*mem.get("SwapFree").unwrap_or(&0));
    // freq
    let mut ghz = 0.0;
    if let Ok(s) = fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq") {
        ghz = s.trim().parse::<f64>().unwrap_or(0.0) / 1e6;
    }
    if ghz == 0.0 {
        let ci = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        for line in ci.lines() {
            if line.starts_with("cpu MHz") {
                ghz = line.split(':').nth(1).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0) / 1000.0;
                break;
            }
        }
    }
    let (disk_pct, disk_used, disk_total, disk_free, disk_label) = disk_info();

    // processes — cache exe/cmdline per (pid,starttime), uid dari metadata dir,
    // io hanya proses sendiri (user lain tak terbaca), fd dihitung tiap 5 snapshot
    struct Raw { st: ProcStat, exe: String, cmd: String, uid: u32, io: Option<u64> }
    static PROC_CACHE: OnceLock<Mutex<HashMap<(i32, u64), (String, String)>>> = OnceLock::new();
    static SNAP_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static HANDLES: OnceLock<Mutex<u64>> = OnceLock::new();
    let snap_n = SNAP_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let count_fds = snap_n % 5 == 0;
    let my_uid = own_uid();
    let cache = PROC_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache_guard = cache.lock().unwrap();
    let mut raws: Vec<Raw> = Vec::new();
    let mut total_threads = 0u64;
    let mut total_handles = 0u64;
    let mut alive: std::collections::HashSet<(i32, u64)> = std::collections::HashSet::new();
    if let Ok(rd) = fs::read_dir("/proc") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(pid) = name.parse::<i32>() else { continue };
            let base = format!("/proc/{}", pid);
            let Ok(stat_text) = fs::read_to_string(format!("{}/stat", base)) else { continue };
            let Some(st) = parse_proc_stat(&stat_text) else { continue };
            total_threads += st.threads;
            use std::os::unix::fs::MetadataExt;
            let uid = e.metadata().map(|m| m.uid()).unwrap_or(0);
            let key = (pid, st.starttime);
            alive.insert(key);
            let (exe, cmd) = cache_guard.entry(key).or_insert_with(|| {
                let exe = fs::read_link(format!("{}/exe", base))
                    .map(|p| p.to_string_lossy().trim_end_matches(" (deleted)").to_string())
                    .unwrap_or_default();
                let cmd = fs::read(format!("{}/cmdline", base))
                    .map(|b| b.split(|c| *c == 0)
                        .filter(|s| !s.is_empty())
                        .map(|s| String::from_utf8_lossy(s).to_string())
                        .collect::<Vec<_>>().join(" ")
                        .chars().take(200).collect::<String>())
                    .unwrap_or_default();
                (exe, cmd)
            }).clone();
            let io = if uid == my_uid {
                fs::read_to_string(format!("{}/io", base)).ok().and_then(|t| {
                    let mut sum = 0u64; let mut found = false;
                    for line in t.lines() {
                        if line.starts_with("read_bytes:") || line.starts_with("write_bytes:") {
                            sum += line.split_whitespace().nth(1).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
                            found = true;
                        }
                    }
                    if found { Some(sum) } else { None }
                })
            } else { None };
            if count_fds {
                if let Ok(fds) = fs::read_dir(format!("{}/fd", base)) {
                    total_handles += fds.count() as u64;
                }
            }
            raws.push(Raw { st, exe, cmd, uid, io });
        }
    }
    cache_guard.retain(|k, _| alive.contains(k));
    drop(cache_guard);
    let handles_cache = HANDLES.get_or_init(|| Mutex::new(0));
    if count_fds { *handles_cache.lock().unwrap() = total_handles; }
    else { total_handles = *handles_cache.lock().unwrap(); }

    let mut guard = prev_state().lock().unwrap();
    let elapsed = guard.as_ref().map(|p| now.duration_since(p.at).as_secs_f64()).unwrap_or(0.0);
    let mut cpu_pct = 0.0;
    if let Some(p) = guard.as_ref() {
        let dt = cpu_now.0.saturating_sub(p.cpu.0) as f64;
        let di = cpu_now.1.saturating_sub(p.cpu.1) as f64;
        if dt > 0.0 { cpu_pct = (1.0 - di / dt) * 100.0; }
    }
    // network rates: pick iface with most traffic delta
    let (mut net_down, mut net_up, mut net_iface) = (0.0, 0.0, String::new());
    if elapsed > 0.0 {
        if let Some(p) = guard.as_ref() {
            let mut best = 0u64;
            for (name, (rx, tx)) in &net_now {
                if let Some((prx, ptx)) = p.net.get(name) {
                    let d = rx.saturating_sub(*prx) + tx.saturating_sub(*ptx);
                    if d >= best {
                        best = d;
                        net_down = rx.saturating_sub(*prx) as f64 * 8.0 / elapsed / 1e6;
                        net_up = tx.saturating_sub(*ptx) as f64 * 8.0 / elapsed / 1e6;
                        net_iface = name.clone();
                    }
                }
            }
        }
    }
    if net_iface.is_empty() {
        net_iface = net_now.keys().next().cloned().unwrap_or_default();
    }
    let net_label = if net_iface.starts_with("wl") { "Wi-Fi" }
        else if net_iface.starts_with('e') { "Ethernet" } else { "Network" }.to_string();

    let desktop = desktop_map();
    let own_pid = std::process::id() as i32;
    let mut groups_map: HashMap<String, Group> = HashMap::new();
    let mut user_agg: HashMap<u32, (f64, u64)> = HashMap::new();
    let mut running: HashMap<String, u64> = HashMap::new();
    let mut new_ticks = HashMap::new();
    let mut new_io = HashMap::new();
    for r in &raws {
        let ticks = r.st.utime + r.st.stime;
        new_ticks.insert(r.st.pid, ticks);
        if let Some(io) = r.io { new_io.insert(r.st.pid, io); }
        let cpu = if elapsed > 0.0 {
            guard.as_ref().and_then(|p| p.proc_ticks.get(&r.st.pid))
                .map(|prev| ticks.saturating_sub(*prev) as f64 / 100.0 / elapsed / logical * 100.0)
                .unwrap_or(0.0)
        } else { 0.0 };
        let disk = match (r.io, guard.as_ref().and_then(|p| p.proc_io.get(&r.st.pid))) {
            (Some(cur), Some(prev)) if elapsed > 0.0 =>
                Some(cur.saturating_sub(*prev) as f64 / elapsed / 1e6),
            (Some(_), _) => Some(0.0),
            _ => None,
        };
        let mem_bytes = (r.st.rss_pages.max(0) as u64) * 4096;
        let exe_base = Path::new(&r.exe).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let mut key = group_key(&exe_base, &r.st.comm);
        if r.exe.is_empty() && r.uid == 0 && mem_bytes == 0 { key = "kernel-threads".into(); }
        *running.entry(key.clone()).or_insert(0) += mem_bytes;
        let ua = user_agg.entry(r.uid).or_insert((0.0, 0));
        ua.0 += cpu; ua.1 += mem_bytes;
        let g = groups_map.entry(key.clone()).or_insert_with(|| {
            let icon = desktop.get(&key).map(|(_, i)| i.clone()).unwrap_or_default();
            Group {
                name: pretty_name(&key, desktop), key: key.clone(), count: 0, pid: r.st.pid,
                status: "Sleeping".into(), cpu: 0.0, mem: 0, disk: None, icon,
                exe: r.exe.clone(), protected: PROTECTED.contains(&key.as_str()),
                nice: r.st.nice, cmd: r.cmd.clone(), own: r.uid == my_uid,
                children: Vec::new(),
            }
        });
        g.count += 1; g.cpu += cpu; g.mem += mem_bytes;
        if let Some(d) = disk { g.disk = Some(g.disk.unwrap_or(0.0) + d); }
        if r.st.state == 'R' { g.status = "Running".into(); }
        else if g.status != "Running" && (r.st.state == 'T' || r.st.state == 't') { g.status = "Suspended".into(); }
        else if g.status != "Running" && g.status != "Suspended" && r.st.state == 'Z' { g.status = "Zombie".into(); }
        if r.uid == my_uid { g.own = true; }
        // main pid = largest RSS member
        let cur_main_mem = g.children.iter().find(|c| c.pid == g.pid).map(|c| c.mem).unwrap_or(0);
        if mem_bytes >= cur_main_mem {
            g.pid = r.st.pid; g.nice = r.st.nice; g.cmd = r.cmd.clone();
            if !r.exe.is_empty() { g.exe = r.exe.clone(); }
        }
        if r.st.pid == own_pid { g.protected = true; }
        g.children.push(Child {
            pid: r.st.pid,
            name: if exe_base.is_empty() { r.st.comm.clone() } else { exe_base },
            status: status_label(r.st.state).into(), cpu: round2(cpu), mem: mem_bytes,
            disk: disk.map(round2), exe: r.exe.clone(), nice: r.st.nice,
            cmd: r.cmd.clone(), own: r.uid == my_uid,
        });
    }
    let mut groups: Vec<Group> = groups_map.into_values().collect();
    for g in &mut groups {
        g.children.sort_by(|a, b| b.mem.cmp(&a.mem));
        g.cpu = round2(g.cpu);
        g.disk = g.disk.map(round2);
        if g.status == "Sleeping" && g.children.iter().all(|c| c.status == "Zombie") { g.status = "Zombie".into(); }
    }
    groups.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));

    *guard = Some(Prev { at: now, cpu: cpu_now, net: net_now, proc_ticks: new_ticks,
        proc_io: new_io, user_agg, running });
    drop(guard);

    let uptime_secs = fs::read_to_string("/proc/uptime").unwrap_or_default()
        .split_whitespace().next().and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0) as u64;
    let hostname = fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
    let (cpu_name, cores, logical_n, l3) = cpu_info();
    let mem_pct = if mem_total > 0 { mem_used as f64 / mem_total as f64 * 100.0 } else { 0.0 };
    let sensors = read_sensors();
    maybe_notify(&sensors, mem_pct);
    Snapshot {
        cpu_pct: round2(cpu_pct), cpu_ghz: round2(ghz),
        mem_pct: round2(mem_pct),
        mem_used, mem_total, mem_avail, swap_used, swap_total,
        disk_pct: round2(disk_pct), disk_used, disk_total, disk_free, disk_label,
        net_mbps: round2(net_down + net_up), net_down: round2(net_down),
        net_up: round2(net_up), net_label, net_iface,
        total_processes: raws.len(), groups, total_threads, total_handles,
        uptime: fmt_uptime(uptime_secs),
        hostname: if hostname.is_empty() { "Linux".into() } else { hostname },
        cpu_name, cores, logical: logical_n, l3, sensors,
    }
}

// ---------- actions ----------
#[derive(Serialize)]
struct EndResult { stopped: bool, remaining: Vec<i32> }
#[tauri::command]
fn end_process(pids: Vec<i32>) -> Result<EndResult, String> {
    let own = std::process::id() as i32;
    let targets: Vec<i32> = pids.into_iter().filter(|p| *p > 1 && *p != own).collect();
    if targets.is_empty() { return Err("Proses ini dilindungi dan tidak bisa dihentikan.".into()); }
    // refuse critical names
    for pid in &targets {
        if let Ok(stat) = fs::read_to_string(format!("/proc/{}/stat", pid)) {
            if let Some(st) = parse_proc_stat(&stat) {
                let exe = fs::read_link(format!("/proc/{}/exe", pid))
                    .map(|p| p.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default())
                    .unwrap_or_default();
                let key = group_key(&exe, &st.comm);
                if PROTECTED.contains(&key.as_str()) {
                    return Err(format!("{} adalah proses sistem kritis dan dilindungi.", st.comm));
                }
            }
        }
    }
    let args: Vec<String> = std::iter::once("-TERM".to_string())
        .chain(targets.iter().map(|p| p.to_string())).collect();
    let _ = Command::new("kill").args(&args).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let mut remaining = targets.clone();
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(250));
        remaining.retain(|pid| {
            match fs::read_to_string(format!("/proc/{}/stat", pid)) {
                Ok(s) => parse_proc_stat(&s).map(|st| st.state != 'Z').unwrap_or(false),
                Err(_) => false,
            }
        });
        if remaining.is_empty() { break; }
    }
    Ok(EndResult { stopped: remaining.is_empty(), remaining })
}
#[tauri::command]
fn run_task(command: String) -> Result<(), String> {
    let cmd = command.trim().to_string();
    if cmd.is_empty() { return Err("Perintah kosong.".into()); }
    let mut child = Command::new("sh").arg("-c").arg(&cmd)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("Gagal menjalankan: {}", e))?;
    std::thread::sleep(Duration::from_millis(300));
    match child.try_wait() {
        Ok(Some(status)) if !status.success() => {
            Err(format!("Perintah berakhir dengan kode {} — mungkin tidak ditemukan.", status.code().unwrap_or(-1)))
        }
        _ => Ok(()),
    }
}
#[tauri::command]
fn get_theme() -> String { read_config().theme }
#[tauri::command]
fn set_theme(theme: String) {
    let mut cfg = read_config();
    cfg.theme = if theme == "light" { "light".into() } else { "dark".into() };
    write_config(&cfg);
}

// ---------- process actions (suspend/resume/nice) ----------
fn validate_target(pid: i32) -> Result<ProcStat, String> {
    if pid <= 1 { return Err(format!("PID {} dilindungi.", pid)); }
    if pid == std::process::id() as i32 { return Err("Pulse sendiri tidak bisa diubah.".into()); }
    use std::os::unix::fs::MetadataExt;
    let uid = fs::metadata(format!("/proc/{}", pid)).map(|m| m.uid())
        .map_err(|_| format!("PID {} sudah tidak ada.", pid))?;
    if uid != own_uid() { return Err(format!("PID {} milik user lain.", pid)); }
    let stat = fs::read_to_string(format!("/proc/{}/stat", pid))
        .map_err(|_| format!("PID {} sudah tidak ada.", pid))?;
    let st = parse_proc_stat(&stat).ok_or_else(|| format!("PID {} tidak terbaca.", pid))?;
    let exe = fs::read_link(format!("/proc/{}/exe", pid))
        .map(|p| p.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default())
        .unwrap_or_default();
    if PROTECTED.contains(&group_key(&exe, &st.comm).as_str()) {
        return Err(format!("{} adalah proses sistem kritis dan dilindungi.", st.comm));
    }
    Ok(st)
}
#[tauri::command]
fn process_action(action: String, pids: Vec<i32>, nice: Option<i64>) -> Result<String, String> {
    if pids.is_empty() { return Err("Tidak ada proses dipilih.".into()); }
    let mut ok = 0usize;
    let mut errors: Vec<String> = Vec::new();
    for pid in &pids {
        if let Err(e) = validate_target(*pid) { errors.push(e); continue; }
        let result = match action.as_str() {
            "suspend" => Command::new("kill").args(["-STOP", &pid.to_string()]).status(),
            "resume" => Command::new("kill").args(["-CONT", &pid.to_string()]).status(),
            "nice" => {
                let n = nice.unwrap_or(0).clamp(-20, 19);
                Command::new("renice").args(["-n", &n.to_string(), "-p", &pid.to_string()])
                    .stdout(Stdio::null()).stderr(Stdio::piped()).status()
            }
            _ => return Err(format!("Aksi tidak dikenal: {}", action)),
        };
        match result {
            Ok(s) if s.success() => ok += 1,
            Ok(s) => errors.push(format!("PID {} ditolak sistem (kode {}). Tanpa sudo, prioritas hanya bisa diturunkan.",
                pid, s.code().unwrap_or(-1))),
            Err(e) => errors.push(format!("PID {}: {}", pid, e)),
        }
    }
    if ok == 0 {
        Err(errors.into_iter().next().unwrap_or_else(|| "Aksi gagal.".into()))
    } else if errors.is_empty() {
        Ok(format!("{} proses diperbarui.", ok))
    } else {
        Ok(format!("{} proses diperbarui, {} gagal: {}", ok, errors.len(), errors[0]))
    }
}
#[tauri::command]
fn open_location(exe: String) -> Result<(), String> {
    let path = PathBuf::from(&exe);
    let dir = path.parent().filter(|d| d.exists())
        .ok_or_else(|| "Folder exe tidak ditemukan.".to_string())?;
    let grove = home().join(".local/bin/grove");
    let mut cmd = if grove.exists() {
        let mut c = Command::new(&grove); c.arg(dir); c
    } else {
        let mut c = Command::new("xdg-open"); c.arg(dir); c
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map(|_| ()).map_err(|e| format!("Gagal membuka folder: {}", e))
}

// ---------- startup apps ----------
#[derive(Serialize)]
struct StartupApp {
    id: String, name: String, publisher: String, impact: String,
    enabled: bool, icon: String,
}
pub fn desktop_enabled(d: &HashMap<String, String>) -> bool {
    if d.get("Hidden").map(|v| v == "true").unwrap_or(false) { return false; }
    if d.get("X-GNOME-Autostart-enabled").map(|v| v == "false").unwrap_or(false) { return false; }
    true
}
#[tauri::command]
fn get_startup() -> Vec<StartupApp> {
    let mut by_id: HashMap<String, (HashMap<String, String>, bool)> = HashMap::new();
    for (dir, is_user) in [(PathBuf::from("/etc/xdg/autostart"), false),
                           (home().join(".config/autostart"), true)] {
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x != "desktop").unwrap_or(true) { continue; }
                if let Ok(text) = fs::read_to_string(&p) {
                    let d = parse_desktop_text(&text);
                    if d.get("Type").map(|t| t != "Application").unwrap_or(false) { continue; }
                    let id = p.file_name().unwrap().to_string_lossy().to_string();
                    if is_user || !by_id.contains_key(&id) { by_id.insert(id, (d, is_user)); }
                }
            }
        }
    }
    let running = prev_state().lock().unwrap().as_ref().map(|p| p.running.clone()).unwrap_or_default();
    let mut apps: Vec<StartupApp> = by_id.into_iter().map(|(id, (d, _))| {
        let exec_base = exec_basename(d.get("Exec").cloned().unwrap_or_default().as_str());
        let mem = running.get(&exec_base).copied().unwrap_or(0);
        let impact = if mem > 300_000_000 { "High" } else if mem > 100_000_000 { "Medium" } else { "Low" };
        let publisher = d.iter()
            .find(|(k, _)| k.to_lowercase().contains("publisher") || k.to_lowercase().contains("vendor"))
            .map(|(_, v)| v.clone())
            .or_else(|| d.get("Comment").map(|c| c.chars().take(48).collect()))
            .unwrap_or_else(|| "—".into());
        StartupApp {
            name: d.get("Name").cloned().unwrap_or_else(|| id.trim_end_matches(".desktop").to_string()),
            id, publisher, impact: impact.into(), enabled: desktop_enabled(&d),
            icon: d.get("Icon").cloned().unwrap_or_default(),
        }
    }).collect();
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}
#[tauri::command]
fn toggle_startup(id: String, enable: bool) -> Result<(), String> {
    if id.contains('/') || !id.ends_with(".desktop") { return Err("ID tidak valid.".into()); }
    let user_dir = home().join(".config/autostart");
    fs::create_dir_all(&user_dir).map_err(|e| e.to_string())?;
    let user_file = user_dir.join(&id);
    let source = if user_file.exists() { user_file.clone() }
        else { PathBuf::from("/etc/xdg/autostart").join(&id) };
    let text = fs::read_to_string(&source).map_err(|e| format!("Tidak bisa membaca {}: {}", id, e))?;
    let mut lines: Vec<String> = text.lines()
        .filter(|l| !l.trim_start().starts_with("Hidden=") && !l.trim_start().starts_with("X-GNOME-Autostart-enabled="))
        .map(|l| l.to_string()).collect();
    // insert keys right after [Desktop Entry]
    let pos = lines.iter().position(|l| l.trim() == "[Desktop Entry]").map(|i| i + 1).unwrap_or(0);
    lines.insert(pos, format!("Hidden={}", if enable { "false" } else { "true" }));
    lines.insert(pos + 1, format!("X-GNOME-Autostart-enabled={}", enable));
    fs::write(&user_file, lines.join("\n") + "\n").map_err(|e| e.to_string())
}

// ---------- users ----------
#[derive(Serialize)]
struct UserRow { name: String, session: String, cpu: f64, mem: u64 }
fn uid_name(uid: u32) -> String {
    if let Ok(passwd) = fs::read_to_string("/etc/passwd") {
        for line in passwd.lines() {
            let f: Vec<&str> = line.split(':').collect();
            if f.len() >= 3 && f[2].parse::<u32>().ok() == Some(uid) { return f[0].to_string(); }
        }
    }
    format!("uid {}", uid)
}
#[tauri::command]
fn get_users() -> Vec<UserRow> {
    let agg = prev_state().lock().unwrap().as_ref().map(|p| p.user_agg.clone()).unwrap_or_default();
    let mut rows: Vec<UserRow> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Ok(out) = Command::new("loginctl").args(["list-sessions", "--no-legend", "--no-pager"]).output() {
        let s = String::from_utf8_lossy(&out.stdout);
        for line in s.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 3 { continue; }
            let (session_id, uid_s, user) = (f[0], f[1], f[2]);
            if !seen.insert(user.to_string()) { continue; }
            let mut state = "Disconnected".to_string();
            if let Ok(o) = Command::new("loginctl")
                .args(["show-session", session_id, "-p", "State", "--value"]).output() {
                let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
                state = if v == "active" { "Active".into() } else { "Disconnected".into() };
            }
            let uid: u32 = uid_s.parse().unwrap_or(0);
            let (cpu, mem) = agg.get(&uid).copied().unwrap_or((0.0, 0));
            rows.push(UserRow { name: user.to_string(), session: state, cpu, mem });
        }
    }
    if rows.is_empty() {
        let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
        let uid = fs::read_to_string("/proc/self/status").unwrap_or_default().lines()
            .find(|l| l.starts_with("Uid:"))
            .and_then(|l| l.split_whitespace().nth(1).and_then(|x| x.parse::<u32>().ok())).unwrap_or(0);
        let (cpu, mem) = agg.get(&uid).copied().unwrap_or((0.0, 0));
        rows.push(UserRow { name: user, session: "Active".into(), cpu, mem });
    }
    rows.sort_by(|a, b| (a.session != "Active").cmp(&(b.session != "Active")));
    rows
}

// ---------- services ----------
#[derive(Serialize)]
struct ServiceRow { name: String, pid: Option<i32>, startup: String, status: String }
pub fn parse_services(units: &str, files: &str) -> Vec<ServiceRow> {
    let mut enabled: HashMap<String, String> = HashMap::new();
    for line in files.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 2 { enabled.insert(f[0].to_string(), f[1].to_string()); }
    }
    let mut rows = Vec::new();
    for line in units.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 4 || !f[0].ends_with(".service") { continue; }
        let name = f[0].trim_end_matches(".service").to_string();
        let status = if f[2] == "failed" || f[3] == "failed" { "Failed" }
            else if f[2] == "active" { "Running" } else { "Stopped" };
        let startup = match enabled.get(f[0]).map(|s| s.as_str()) {
            Some("enabled") | Some("enabled-runtime") => "Automatic",
            _ => "Manual",
        };
        rows.push(ServiceRow { name, pid: None, startup: startup.into(), status: status.into() });
    }
    rows.sort_by(|a, b| {
        let rank = |s: &str| match s { "Running" => 0, "Failed" => 1, _ => 2 };
        rank(&a.status).cmp(&rank(&b.status)).then(a.name.cmp(&b.name))
    });
    rows
}
#[tauri::command]
fn get_services() -> Vec<ServiceRow> {
    let units = Command::new("systemctl")
        .args(["list-units", "--type=service", "--all", "--no-legend", "--no-pager", "--plain"])
        .output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let files = Command::new("systemctl")
        .args(["list-unit-files", "--type=service", "--no-legend", "--no-pager"])
        .output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let mut rows = parse_services(&units, &files);
    // MainPID for running services, one batch call
    let running: Vec<String> = rows.iter().filter(|r| r.status == "Running")
        .map(|r| format!("{}.service", r.name)).collect();
    if !running.is_empty() {
        let mut args = vec!["show".to_string(), "--property=Id,MainPID".to_string()];
        args.extend(running);
        if let Ok(out) = Command::new("systemctl").args(&args).output() {
            let s = String::from_utf8_lossy(&out.stdout);
            let mut cur_id = String::new();
            let mut pids: HashMap<String, i32> = HashMap::new();
            for line in s.lines() {
                if let Some(v) = line.strip_prefix("Id=") { cur_id = v.trim_end_matches(".service").to_string(); }
                if let Some(v) = line.strip_prefix("MainPID=") {
                    if let Ok(pid) = v.parse::<i32>() { if pid > 0 { pids.insert(cur_id.clone(), pid); } }
                }
            }
            for r in &mut rows { r.pid = pids.get(&r.name).copied(); }
        }
    }
    rows
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_snapshot, get_icons, end_process, run_task, get_theme, set_theme,
            get_config, set_alerts, process_action, open_location,
            get_startup, toggle_startup, get_users, get_services
        ])
        .run(tauri::generate_context!())
        .expect("error while running Pulse");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stat_with_spaces_in_comm() {
        let s = "4821 (Web Content) S 1 4821 4821 0 -1 4194560 100 0 0 0 50 25 0 0 20 0 12 0 1000 500000000 60000";
        let p = parse_proc_stat(s).unwrap();
        assert_eq!(p.pid, 4821); assert_eq!(p.comm, "Web Content");
        assert_eq!(p.utime, 50); assert_eq!(p.stime, 25);
        assert_eq!(p.threads, 12); assert_eq!(p.rss_pages, 60000);
    }
    #[test]
    fn cpu_line() {
        let (total, idle) = parse_cpu_line("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4 5\n").unwrap();
        assert_eq!(total, 1000); assert_eq!(idle, 850);
    }
    #[test]
    fn meminfo() {
        let m = parse_meminfo("MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\n");
        assert_eq!(m["MemTotal"], 16384000 * 1024);
    }
    #[test]
    fn net_dev() {
        let v = parse_net_dev("h1\nh2\n  wlan0: 1000 10 0 0 0 0 0 0 500 5 0 0 0 0 0 0\n");
        assert_eq!(v, vec![("wlan0".to_string(), 1000, 500)]);
    }
    #[test]
    fn grouping() {
        assert_eq!(group_key("", "kworker/0:1H"), "kernel-threads");
        assert_eq!(group_key("Firefox", "firefox"), "firefox");
        assert_eq!(group_key("code.bin", "code"), "code");
    }
    #[test]
    fn uptime_fmt() {
        assert_eq!(fmt_uptime(2 * 86400 + 4 * 3600 + 18 * 60), "2d 04h 18m");
        assert_eq!(fmt_uptime(65 * 60), "1h 05m");
        assert_eq!(fmt_uptime(300), "5m");
    }
    #[test]
    fn desktop_parse_and_enabled() {
        let d = parse_desktop_text("[Desktop Entry]\nName=Spotify\nExec=spotify %U\nHidden=true\n[Other]\nName=X\n");
        assert_eq!(d["Name"], "Spotify");
        assert!(!desktop_enabled(&d));
        let d2 = parse_desktop_text("[Desktop Entry]\nName=A\nExec=a\n");
        assert!(desktop_enabled(&d2));
        assert_eq!(exec_basename("/usr/bin/firefox %u"), "firefox");
    }
    #[test]
    fn services_parse() {
        let units = "NetworkManager.service loaded active running Network Manager\ndocker.service loaded inactive dead Docker\nbad.service loaded failed failed Bad\n";
        let files = "NetworkManager.service enabled enabled\ndocker.service disabled disabled\nbad.service static -\n";
        let rows = parse_services(units, files);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "NetworkManager");
        assert_eq!(rows[0].startup, "Automatic");
        assert_eq!(rows[0].status, "Running");
        assert_eq!(rows[1].status, "Failed");
        assert_eq!(rows[2].name, "docker");
        assert_eq!(rows[2].startup, "Manual");
    }
    #[test]
    fn end_and_run_dummy() {
        // run_task spawns a dummy sleep; end_process stops only that dummy
        run_task("sleep 30".into()).unwrap();
        let out = Command::new("pgrep").args(["-x", "sleep"]).output().unwrap();
        let pids: Vec<i32> = String::from_utf8_lossy(&out.stdout).lines()
            .filter_map(|l| l.trim().parse().ok()).collect();
        assert!(!pids.is_empty());
        let r = end_process(pids).unwrap();
        assert!(r.stopped);
        assert!(run_task("pulse-no-such-command-xyz".into()).is_err());
        assert!(end_process(vec![1]).is_err());
    }
    #[test]
    fn toggle_startup_dummy() {
        let dir = std::env::temp_dir().join("pulse-test-home");
        let auto = dir.join(".config/autostart");
        fs::create_dir_all(&auto).unwrap();
        fs::write(auto.join("dummy.desktop"),
            "[Desktop Entry]\nType=Application\nName=Dummy\nExec=sleep 5\n").unwrap();
        std::env::set_var("HOME", &dir);
        toggle_startup("dummy.desktop".into(), false).unwrap();
        let text = fs::read_to_string(auto.join("dummy.desktop")).unwrap();
        assert!(text.contains("Hidden=true"));
        toggle_startup("dummy.desktop".into(), true).unwrap();
        let text = fs::read_to_string(auto.join("dummy.desktop")).unwrap();
        assert!(text.contains("Hidden=false"));
        // config: theme + alerts saling menjaga
        set_alerts(false);
        set_theme("light".into());
        let cfg = read_config();
        assert_eq!(cfg.theme, "light");
        assert!(!cfg.alerts);
        set_theme("dark".into());
        assert!(!read_config().alerts);
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn sensor_parsers() {
        assert_eq!(parse_pressure_some_avg10(
            "some avg10=1.25 avg60=0.50 avg300=0.10 total=123\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=45\n"),
            Some(1.25));
        assert_eq!(parse_pressure_some_avg10(""), None);
        assert_eq!(parse_temp_milli("84500\n"), Some(84.5));
        assert_eq!(parse_temp_milli("junk"), None);
        let p = parse_proc_stat("4821 (Web Content) S 1 4821 4821 0 -1 4194560 100 0 0 0 50 25 0 0 20 7 12 0 1000 500000000 60000").unwrap();
        assert_eq!(p.nice, 7);
        assert_eq!(p.starttime, 1000);
        assert_eq!(status_label('T'), "Suspended");
    }
    #[test]
    fn alert_threshold_cooldown() {
        let mut a = AlertState::default();
        // panas tapi belum 30 dtk: tidak bunyi
        assert!(a.evaluate(1000, Some(92.0), 50.0, true).is_empty());
        assert!(a.evaluate(1029, Some(92.0), 50.0, true).is_empty());
        // 30 dtk berkelanjutan: bunyi sekali
        assert_eq!(a.evaluate(1030, Some(92.0), 50.0, true), vec![AlertKind::CpuTemp]);
        // cooldown 10 menit: tidak bunyi lagi walau tetap panas
        assert!(a.evaluate(1100, Some(95.0), 50.0, true).is_empty());
        assert!(a.evaluate(1629, Some(95.0), 50.0, true).is_empty());
        assert_eq!(a.evaluate(1630, Some(95.0), 50.0, true), vec![AlertKind::CpuTemp]);
        // turun di bawah ambang mereset hitungan sustained
        let mut b = AlertState::default();
        assert!(b.evaluate(0, Some(91.0), 95.0, true).is_empty());
        assert!(b.evaluate(20, Some(80.0), 50.0, true).is_empty());
        assert!(b.evaluate(45, Some(91.0), 95.0, true).is_empty());
        // RAM saja, dan toggle mati = tidak bunyi tapi state tetap jalan
        let mut c = AlertState::default();
        assert!(c.evaluate(0, Some(70.0), 91.0, false).is_empty());
        assert!(c.evaluate(31, Some(70.0), 91.0, false).is_empty());
        let mut d = AlertState::default();
        d.evaluate(0, None, 92.0, true);
        assert_eq!(d.evaluate(30, None, 92.0, true), vec![AlertKind::Ram]);
    }
    #[test]
    fn suspend_resume_nice_dummy() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id() as i32;
        let state = || parse_proc_stat(&fs::read_to_string(format!("/proc/{}/stat", pid)).unwrap()).unwrap();
        process_action("suspend".into(), vec![pid], None).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(state().state, 'T');
        process_action("resume".into(), vec![pid], None).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_ne!(state().state, 'T');
        process_action("nice".into(), vec![pid], Some(10)).unwrap();
        assert_eq!(state().nice, 10);
        // menaikkan prioritas kembali: boleh berhasil (RLIMIT_NICE/CAP_SYS_NICE
        // di sesi user) atau ditolak jujur — yang penting tidak diam-diam salah
        match process_action("nice".into(), vec![pid], Some(0)) {
            Ok(_) => assert_eq!(state().nice, 0),
            Err(_) => assert_eq!(state().nice, 10),
        }
        assert!(process_action("suspend".into(), vec![1], None).is_err());
        assert!(process_action("suspend".into(), vec![std::process::id() as i32], None).is_err());
        let _ = child.kill();
        let _ = child.wait();
    }
    #[test]
    fn b64_works() { assert_eq!(b64(b"hello"), "aGVsbG8="); assert_eq!(b64(b"hi"), "aGk="); }
}
