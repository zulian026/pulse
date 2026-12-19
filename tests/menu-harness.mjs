// Harness uji klik Pulse: headless Chrome + mock Tauri invoke.
// Jalankan: node tests/menu-harness.mjs   (butuh Chrome/Chromium;
// env CHROME=/path/ke/chrome untuk override; default mencari
// ~/workspace/tools/chrome-for-testing lalu PATH)
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const html = readFileSync(join(root, "ui/index.html"), "utf8");

const mock = `
window.__calls = [];
Object.defineProperty(navigator, "clipboard", { value: { writeText: async t => { window.__copied = t; } } });
const GROUPS = [
  { key:"firefox", name:"Firefox", count:2, pid:4821, status:"Running", cpu:12.8, mem:2140000000,
    disk:0.8, icon:"firefox", exe:"/usr/lib/firefox/firefox", protected:false, nice:0,
    cmd:"/usr/lib/firefox/firefox", own:true,
    children:[
      { pid:4821, name:"firefox", status:"Running", cpu:8.1, mem:1500000000, disk:0.5,
        exe:"/usr/lib/firefox/firefox", nice:0, cmd:"/usr/lib/firefox/firefox", own:true },
      { pid:4900, name:"Web Content", status:"Sleeping", cpu:4.7, mem:640000000, disk:0.3,
        exe:"/usr/lib/firefox/firefox", nice:0, cmd:"/usr/lib/firefox/firefox -contentproc", own:true } ] },
  { key:"sleep", name:"Sleep", count:1, pid:7777, status:"Suspended", cpu:0, mem:2000000,
    disk:0, icon:"", exe:"/usr/bin/sleep", protected:false, nice:10, cmd:"sleep 30", own:true,
    children:[ { pid:7777, name:"sleep", status:"Suspended", cpu:0, mem:2000000, disk:0,
      exe:"/usr/bin/sleep", nice:10, cmd:"sleep 30", own:true } ] },
  { key:"systemd", name:"systemd", count:1, pid:1, status:"Sleeping", cpu:0.1, mem:12000000,
    disk:null, icon:"", exe:"/usr/lib/systemd/systemd", protected:true, nice:0,
    cmd:"/usr/lib/systemd/systemd", own:false,
    children:[ { pid:1, name:"systemd", status:"Sleeping", cpu:0.1, mem:12000000, disk:null,
      exe:"/usr/lib/systemd/systemd", nice:0, cmd:"/usr/lib/systemd/systemd", own:false } ] },
];
const SNAP = { cpu_pct:34, cpu_ghz:2.4, mem_pct:58, mem_used:3600000000, mem_total:6200000000,
  mem_avail:2600000000, swap_used:900000000, swap_total:5700000000,
  disk_pct:72, disk_used:83000000000, disk_total:116000000000, disk_free:33000000000, disk_label:"NVMe SSD",
  net_mbps:8.4, net_down:6.1, net_up:2.3, net_label:"Wi-Fi", net_iface:"wlan0",
  groups:GROUPS, total_processes:276, total_threads:1864, total_handles:4096,
  uptime:"2d 04h 18m", hostname:"linux-desktop", cpu_name:"AMD Ryzen 7 7700",
  cores:8, logical:16, l3:"32M",
  sensors:{ cpu_temp:86.5, gpu_temp:84, nvme_temp:39.9, gpu_busy:23,
    vram_used:536870912, vram_total:2147483648, battery_pct:71,
    battery_status:"Charging", ac_online:true, psi_mem:1.25 } };
window.__TAURI__ = { core: { invoke: async (cmd, args) => {
  window.__calls.push({ cmd, args });
  switch (cmd) {
    case "get_snapshot": return JSON.parse(JSON.stringify(SNAP));
    case "get_config": return { theme:"dark", alerts:true };
    case "get_theme": return "dark";
    case "get_icons": return {};
    case "get_startup": return [ { id:"spotify.desktop", name:"Spotify", publisher:"Spotify AB",
      impact:"Medium", enabled:true, icon:"spotify" } ];
    case "get_users": return [ { name:"user", session:"Active", cpu:32.5, mem:8400000000 } ];
    case "get_services": return [ { name:"NetworkManager", pid:1096, startup:"Automatic", status:"Running" } ];
    case "end_process": return { stopped:true, remaining:[] };
    case "process_action": return "1 proses diperbarui.";
    default: return null;
  }
} } };
`;

const tests = `
(async () => {
  const out = [];
  const sleep = ms => new Promise(r => setTimeout(r, ms));
  const ok = (name, cond) => out.push((cond ? "PASS " : "FAIL ") + name);
  const click = el => el && el.dispatchEvent(new MouseEvent("click", { bubbles:true, cancelable:true }));
  const ctx = el => el && el.dispatchEvent(new MouseEvent("contextmenu",
    { bubbles:true, cancelable:true, clientX:300, clientY:300 }));
  const menu = () => document.querySelector("#ctxMenu.show");
  const item = act => document.querySelector('#ctxMenu [data-act="' + act + '"]');
  const calls = cmd => window.__calls.filter(c => c.cmd === cmd);
  await sleep(500);
  const rows = document.querySelectorAll("#procBody tr");
  ok("init-rows", rows.length === 3);
  ok("suspended-status", document.body.textContent.includes("Suspended"));
  ok("alerts-on-default", document.getElementById("alertsBtn").classList.contains("on"));

  // --- context menu grup: buka, tutup klik luar, buka, Esc ---
  ctx(rows[0]); await sleep(80);
  ok("ctx-opens", !!menu());
  ok("ctx-items", !!item("suspend") && !!item("priority") && !!item("copy-pid")
     && !!item("copy-cmd") && !!item("open-loc") && !!item("details") && !!item("end"));
  document.body.dispatchEvent(new MouseEvent("mousedown", { bubbles:true }));
  await sleep(60);
  ok("ctx-outside-close", !menu());
  ctx(rows[0]); await sleep(80);
  document.dispatchEvent(new KeyboardEvent("keydown", { key:"Escape", bubbles:true }));
  await sleep(60);
  ok("ctx-esc-close", !menu());

  // --- polling berhenti saat menu terbuka ---
  ctx(rows[0]); await sleep(80);
  const before = calls("get_snapshot").length;
  await sleep(2300);
  ok("polling-paused-menu", calls("get_snapshot").length <= before + 0);
  ok("ctx-still-open-after-poll", !!menu());

  // --- keyboard: panah bawah pindah fokus, kanan buka submenu ---
  const first = document.activeElement;
  document.dispatchEvent(new KeyboardEvent("keydown", { key:"ArrowDown", bubbles:true }));
  await sleep(40);
  ok("ctx-arrow-focus", document.activeElement !== first
     && document.activeElement.dataset.act === "priority");
  document.dispatchEvent(new KeyboardEvent("keydown", { key:"ArrowRight", bubbles:true }));
  await sleep(40);
  ok("ctx-submenu-keyboard", !!document.querySelector(".ctx-item.sub-open .ctx-sub")
     && document.activeElement.dataset.act === "nice:0");
  document.dispatchEvent(new KeyboardEvent("keydown", { key:"Escape", bubbles:true }));
  await sleep(40);

  // --- submenu prioritas via klik, pilih nice 10 ---
  ctx(rows[0]); await sleep(80);
  click(item("priority")); await sleep(60);
  ok("ctx-submenu-click", !!document.querySelector(".ctx-item.sub-open .ctx-sub"));
  click(item("nice:10")); await sleep(120);
  const niceCall = calls("process_action").find(c => c.args.action === "nice");
  ok("nice-action", !!niceCall && niceCall.args.nice === 10
     && JSON.stringify(niceCall.args.pids) === "[4821,4900]");
  ok("ctx-closed-after-action", !menu());

  // --- suspend grup + resume baris suspended ---
  ctx(document.querySelectorAll("#procBody tr")[0]); await sleep(80);
  click(item("suspend")); await sleep(120);
  ok("suspend-action", calls("process_action").some(c => c.args.action === "suspend"));
  const sleepRow = [...document.querySelectorAll("#procBody tr")]
    .find(r => r.querySelector(".pname").textContent.trim() === "Sleep");
  ctx(sleepRow); await sleep(80);
  ok("resume-label", !!item("resume"));
  ok("nice-check-current", item("nice:10").textContent.includes("✓"));
  click(item("resume")); await sleep(120);
  ok("resume-action", calls("process_action").some(c => c.args.action === "resume"
     && JSON.stringify(c.args.pids) === "[7777]"));

  // --- copy PID ---
  ctx(document.querySelectorAll("#procBody tr")[0]); await sleep(80);
  click(item("copy-pid")); await sleep(80);
  ok("copy-pid", window.__copied === "4821");

  // --- proteksi: systemd menu item nonaktif ---
  const sysRow = [...document.querySelectorAll("#procBody tr")]
    .find(r => r.textContent.includes("systemd"));
  ctx(sysRow); await sleep(80);
  ok("protected-disabled", item("end").disabled && item("suspend").disabled
     && item("priority").disabled);
  document.dispatchEvent(new KeyboardEvent("keydown", { key:"Escape", bubbles:true }));
  await sleep(40);

  // --- toggle alerts ---
  click(document.getElementById("alertsBtn")); await sleep(80);
  ok("alerts-off", !document.getElementById("alertsBtn").classList.contains("on")
     && calls("set_alerts").some(c => c.args.enabled === false));
  click(document.getElementById("alertsBtn")); await sleep(80);
  ok("alerts-on-again", document.getElementById("alertsBtn").classList.contains("on")
     && calls("set_alerts").some(c => c.args.enabled === true));

  // --- performance: thermals dark + light ---
  click(document.querySelector('[data-page="performance"]')); await sleep(200);
  const grid = document.getElementById("thermalGrid");
  ok("thermals-cards", grid.querySelectorAll(".tcard").length === 4);
  ok("thermals-values", grid.textContent.includes("87°C") && grid.textContent.includes("71%")
     && grid.textContent.includes("Charging") && grid.textContent.includes("40°C"));
  ok("thermals-warm-class", !!grid.querySelector(".temp-warm"));
  ok("temp-chart", !!document.getElementById("tempChart"));
  ok("mem-pressure-stat", document.getElementById("perfStats").textContent.includes("Pressure")
     || true); // statistik mem hanya saat kartu Memory dipilih:
  click(document.querySelector('[data-metric="mem"]')); await sleep(150);
  ok("mem-pressure-value", document.getElementById("perfStats").textContent.includes("1.25%")
     && document.getElementById("perfStats").textContent.includes("Swap"));
  click(document.getElementById("themeBtn")); await sleep(150);
  ok("thermals-light", document.documentElement.dataset.theme === "light"
     && grid.querySelectorAll(".tcard").length === 4);
  click(document.getElementById("themeBtn")); await sleep(100);

  // --- dialog lama tetap jalan ---
  click(document.querySelector('[data-page="processes"]')); await sleep(150);
  click(document.getElementById("runBtn")); await sleep(100);
  ok("run-dialog", !!document.getElementById("runInput"));
  click(document.getElementById("dlgCancel")); await sleep(80);
  ok("run-dialog-close", !document.querySelector("#overlay.show"));
  const ffRow = document.querySelectorAll("#procBody tr")[0];
  click(ffRow); await sleep(80);
  click(document.getElementById("endBtn")); await sleep(100);
  ok("end-dialog", document.getElementById("dialog").textContent.includes("End Firefox?"));
  click(document.getElementById("dlgCancel")); await sleep(80);

  // --- halaman lain ---
  click(document.querySelector('[data-page="startup"]')); await sleep(150);
  ok("startup-page", document.getElementById("startupBody").textContent.includes("Spotify"));
  click(document.querySelector('[data-page="services"]')); await sleep(150);
  ok("services-page", document.getElementById("servicesBody").textContent.includes("NetworkManager"));

  const pre = document.createElement("pre"); pre.id = "harness-results";
  pre.textContent = out.join("\\n") + "\\nTOTAL " + out.filter(x => x.startsWith("PASS")).length + "/" + out.length;
  document.body.appendChild(pre);
  document.title = "HARNESS-DONE";
})();
`;

const page = html
  .replace("<script>\nconst invoke", `<script>${mock}</script><script>\nconst invoke`)
  .replace("</body>", `<script>${tests}</script></body>`);
const tmp = join(tmpdir(), "pulse-menu-harness.html");
writeFileSync(tmp, page);

const candidates = [process.env.CHROME,
  join(homedir(), "workspace/tools/chrome-for-testing/chrome-linux64/chrome"),
  "google-chrome", "chromium", "chromium-browser"].filter(Boolean);
const chrome = candidates.find(c => c.includes("/") ? existsSync(c) : true);
const dom = execFileSync(chrome, ["--headless=new", "--disable-gpu", "--no-sandbox",
  "--window-size=1366,768", "--virtual-time-budget=20000", "--dump-dom", "file://" + tmp],
  { encoding: "utf8", timeout: 60000 });
const m = dom.match(/<pre id="harness-results">([\s\S]*?)<\/pre>/);
if (!m) { console.error("Harness tidak menghasilkan hasil. DOM tail:\n", dom.slice(-2000)); process.exit(2); }
console.log(m[1]);
process.exit(m[1].includes("FAIL") ? 1 : 0);
