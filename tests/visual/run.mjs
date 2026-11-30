// Headless layout, accessibility and leak checks of the interface on sample data.
//   node tests/visual/run.mjs [layout] [memory] [--shots <folder>]
// Uses its own Edge profile in the temp folder; it opens no window and touches
// neither the installed app nor any MIDI device.
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { createServer } from "vite";

const args = process.argv.slice(2);
const shots = args.includes("--shots") ? args[args.indexOf("--shots") + 1] : null;
const wants = (name) => !args.some((a) => a === "layout" || a === "memory") || args.includes(name);
const PAGES = ["Dashboard", "Virtual Ports", "Routing", "Mapping", "Filters", "Monitor", "Processing", "Profiles", "Diagnostics", "Settings"];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
const check = (name, ok, detail = "") => {
  if (!ok) failures.push(`${name} ${detail}`);
  console.log(`${ok ? "pass" : "FAIL"}  ${name}${detail ? `  ${detail}` : ""}`);
};

const server = await createServer({ server: { port: 1437, strictPort: false }, logLevel: "error" });
await server.listen();
const base = `${server.resolvedUrls.local[0]}tests/visual/index.html`;
const edge = [process.env["ProgramFiles(x86)"], process.env.ProgramFiles].map((p) => `${p}/Microsoft/Edge/Application/msedge.exe`).find(existsSync);
const profile = mkdtempSync(path.join(os.tmpdir(), "midihub-visual-"));
const browser = spawn(edge, ["--headless=new", "--disable-gpu", "--no-first-run", "--hide-scrollbars", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });

let closeBrowser = async () => {};
try {
  const portFile = path.join(profile, "DevToolsActivePort");
  for (let i = 0; i < 150 && !existsSync(portFile); i++) await sleep(200);
  const port = readFileSync(portFile, "utf8").split("\n")[0];
  const target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === "page");
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  let id = 0;
  const pending = new Map();
  const errors = [];
  socket.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.id) pending.get(m.id)?.(m);
    else if (m.method === "Runtime.exceptionThrown") errors.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
    else if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") errors.push(m.params.args.map((a) => a.value ?? a.description).join(" "));
  };
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    const n = ++id;
    pending.set(n, (m) => { pending.delete(n); m.error ? reject(new Error(`${method}: ${m.error.message}`)) : resolve(m.result); });
    socket.send(JSON.stringify({ id: n, method, params }));
  });
  const run = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description);
    return r.result.value;
  };
  // Ask the browser to quit: ending only the launcher leaves its processes running.
  closeBrowser = () => Promise.race([send("Browser.close").catch(() => {}), sleep(5000)]);
  await send("Runtime.enable");
  await send("Page.enable");
  const open = async (width, height, query = "", scale = 1) => {
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
    await send("Page.navigate", { url: `${base}?${query}` });
    for (let i = 0; i < 100; i++) {
      await sleep(150);
      if (await run(`!!document.querySelector('nav') && location.search === ${JSON.stringify(query ? `?${query}` : "")}`).catch(() => false)) break;
    }
    await sleep(500);
  };
  const go = async (page) => { await run(`document.querySelector('nav [aria-label=${JSON.stringify(page)}]').click()`); await sleep(350); };
  const shot = async (name) => {
    if (!shots) return;
    mkdirSync(shots, { recursive: true });
    const { data } = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(path.join(shots, `${name}.png`), Buffer.from(data, "base64"));
  };

  // Memory first: it needs a tab that has not loaded the page dozens of times.
  if (wants("memory")) {
    await send("HeapProfiler.enable");
    await send("Performance.enable");
    const sample = async (label) => {
      // Forced collection is part of the measurement only, never of the app.
      await send("HeapProfiler.collectGarbage");
      await sleep(400);
      const m = Object.fromEntries((await send("Performance.getMetrics")).metrics.map((x) => [x.name, x.value]));
      const probe = await run("({ intervals: probe.intervals(), listeners: probe.listeners() })");
      const row = { label, heapMB: +(m.JSHeapUsedSize / 1048576).toFixed(2), nodes: m.Nodes, domListeners: m.JSEventListeners, ...probe };
      console.log(`      ${JSON.stringify(row)}`);
      return row;
    };
    await open(1120, 700, "");
    await sleep(2000);
    const start = await sample("Dashboard after launch");
    const cycle = async () => { for (const page of PAGES) await go(page); await go("Dashboard"); };
    await cycle();
    const one = await sample("after one visit to every screen");
    for (let i = 0; i < 6; i++) await cycle();
    const seven = await sample("after seven visits");
    for (let i = 0; i < 30; i++) {
      await run(`document.querySelector('nav [aria-label^="Update log"]').click()`);
      await sleep(60);
      await run(`document.querySelector('dialog button').click()`);
      await sleep(40);
    }
    const dialogs = await sample("after 30 dialogs");
    for (const page of ["Routing", "Monitor"]) { await go(page); await sleep(4000); await sample(`${page} open 4 s`); }
    await go("Dashboard");
    await sleep(1000);
    const end = await sample("back on Dashboard");
    check("no timers or app listeners accumulate", end.intervals === start.intervals && end.listeners === start.listeners, `${start.intervals}/${start.listeners} -> ${end.intervals}/${end.listeners}`);
    check("DOM nodes and listeners stay level across repeated use", end.nodes <= one.nodes * 1.25 && end.domListeners <= one.domListeners * 1.25, `nodes ${one.nodes} -> ${end.nodes}, listeners ${one.domListeners} -> ${end.domListeners}`);
    check("script memory stops growing", seven.heapMB - one.heapMB < 3 && end.heapMB - dialogs.heapMB < 5, `${one.heapMB} -> ${seven.heapMB} -> ${dialogs.heapMB} -> ${end.heapMB} MB`);

    const asked = async (ms) => { const a = await run("({ ...probe.calls })"); await sleep(ms); const b = await run("({ ...probe.calls })"); return Object.fromEntries(Object.keys(b).map((k) => [k, b[k] - (a[k] ?? 0)]).filter((e) => e[1])); };
    console.log(`      calls in 5 s, Dashboard shown: ${JSON.stringify(await asked(5000))}`);
    await go("Settings");
    await sleep(500);
    console.log(`      calls in 5 s, Settings shown: ${JSON.stringify(await asked(5000))}`);
    await go("Dashboard");
    await run("probe.visibility(false)");
    await sleep(700);
    const hidden = await asked(5000);
    check("a hidden window asks the engine for nothing", Object.keys(hidden).length === 0, JSON.stringify(hidden));
    await sample("hidden");
  }
  if (wants("layout")) {
    // CSS pixels: the last three are a 1920x1080 screen at 125, 150 and 200 %.
    const sizes = [[1120, 700], [1280, 680], [1366, 728], [1600, 860], [1920, 1040], [1536, 824], [1280, 680, 1.5], [960, 500], [760, 520]];
    for (const [w, h, scale = 1] of sizes) {
      for (const routes of [5, 12]) {
        await open(w, h, `routes=${routes}`, scale);
        const d = await run(`(() => { const m = document.querySelector('main').getBoundingClientRect(), k = document.querySelector('.keyboard').getBoundingClientRect(); return { top: k.top, bottom: k.bottom, mt: m.top, mb: m.bottom, h: k.height }; })()`);
        check(`keyboard visible without scrolling, ${w}x${h}, ${routes} routes`, d.top >= d.mt && d.bottom <= d.mb + 1 && d.h >= 36, `keys ${Math.round(d.top)}-${Math.round(d.bottom)} of ${Math.round(d.mt)}-${Math.round(d.mb)}`);
        const reach = await run(`(() => { const m = document.querySelector('main'); const rows = [...document.querySelectorAll('.links > li')]; rows.at(-1).scrollIntoView({ block: 'center' }); const r = rows.at(-1).getBoundingClientRect(), k = document.querySelector('.keys').getBoundingClientRect(); const ok = r.bottom <= k.top + 1 || r.top >= k.bottom - 1; m.scrollTop = 0; return { ok, r: [r.top, r.bottom], k: [k.top, k.bottom], n: rows.length }; })()`);
        check(`last route can be scrolled clear of the keyboard, ${w}x${h}, ${routes} routes`, reach.ok && reach.n === routes, JSON.stringify(reach));
        if (routes === 5) await shot(`dashboard-${w}x${h}`);
      }
      await open(w, h, "routes=5", scale);
      for (const page of PAGES) {
        await go(page);
        const r = await run(`(() => {
          const m = document.querySelector('main');
          const wide = m.scrollWidth - m.clientWidth;
          const name = (e) => (e.getAttribute('aria-label') || e.labels?.[0]?.textContent || e.textContent || e.getAttribute('title') || e.getAttribute('placeholder') || '').trim();
          const unnamed = [...document.querySelectorAll('button, input, select, textarea, summary, [role=switch]')].filter((e) => e.offsetParent && !name(e)).map((e) => e.outerHTML.slice(0, 80));
          return { wide, unnamed, h1: document.querySelectorAll('h1').length, broken: !!document.body.textContent.includes('could not be displayed') };
        })()`);
        check(`${page} ${w}x${h}: no sideways overflow, named controls, one heading`, r.wide <= 1 && r.unnamed.length === 0 && r.h1 === 1 && !r.broken, r.wide > 1 || r.unnamed.length || r.h1 !== 1 || r.broken ? JSON.stringify(r) : "");
        if (w === 1120) await shot(page.replace(" ", ""));
      }
    }
    await open(1120, 700, "theme=light");
    await shot("dashboard-light");
    const still = await run(`getComputedStyle(document.querySelector('main')).animationName`);
    check("light theme has no page animation", still === "none", still);
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    await open(1120, 700, "");
    const reduced = await run(`[document.documentElement.dataset.motion, getComputedStyle(document.querySelector('main')).animationName].join()`);
    check("reduced motion switches animation off", reduced === "off,none", reduced);
    await send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }] });
    await open(1120, 700, "");
    await shot("dashboard-high-contrast");
    const outline = await run(`getComputedStyle(document.querySelector('.nav.on')).outlineStyle`);
    check("high contrast outlines the current screen", outline === "solid", outline);
    await send("Emulation.setEmulatedMedia", { features: [] });
    // Keyboard only: Tab reaches the controls in order and focus is visible.
    await open(1120, 700, "");
    const order = [];
    for (let i = 0; i < 16; i++) {
      await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
      await send("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
      order.push(await run(`(() => { const e = document.activeElement; return [(e.getAttribute('aria-label') || e.textContent || '').trim(), getComputedStyle(e).outlineStyle]; })()`));
    }
    check("Tab walks the sidebar then the Dashboard with a visible focus ring", order[0][0] === "Dashboard" && order.every((o) => o[1] === "solid") && order.some((o) => o[0] === "PC sound"), order.map((o) => o[0]).join(" > "));
  }

  check("no script errors", errors.length === 0, errors.slice(0, 3).join(" | "));
} finally {
  await closeBrowser();
  // Anything still alive in this run's own process tree.
  spawnSync("taskkill", ["/PID", String(browser.pid), "/T", "/F"], { stdio: "ignore" });
  await server.close();
  await sleep(1500);
  try {
    rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
  } catch {
    console.log(`note: the temporary browser profile could not be removed yet: ${profile}`);
  }
}
console.log(failures.length ? `\n${failures.length} failed` : "\nall checks passed");
process.exit(failures.length ? 1 : 0);
