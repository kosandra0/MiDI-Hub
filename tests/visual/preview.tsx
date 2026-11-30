// The real interface on sample data, for the headless layout and memory checks
// (tests/visual/run.mjs). Never part of a build.
import { createRoot } from "react-dom/client";
import { App } from "../../src/app/App";
import type { Api } from "../../src/app/api";
import { emptyRoute, PC_SYNTH } from "../../src/app/midi";
import type { Endpoint, MonitorRow, Snapshot } from "../../src/app/types";
import "../../src/styles/app.css";

const q = new URLSearchParams(location.search);
const count = Number(q.get("routes") ?? 5);
const ep = (id: string, name: string, direction: Endpoint["direction"]): Endpoint => ({ id, name, direction, backend: "winmm", kind: "system", ambiguous: false, open: true, muted: false, listening: false, messages: 120, lastActivityMs: Date.now(), error: null });
const keys = ep("i1", "ST-50", "source");
const names = [PC_SYNTH, "Piano Logger", "Music Lab", "Chrome", "Roblox"];
const outs = Array.from({ length: count }, (_, i) => ep(`o${i}`, names[i] ?? `A destination with a rather long device name ${i}`, "destination"));
const routes = outs.map((o, i) => ({ ...emptyRoute(keys, o), id: `r${i}`, name: `ST-50 → ${o.name}`, muted: i === 0, enabled: i !== 4 }));
const timing = { samples: 1024, medianUs: 40, p95Us: 120, p99Us: 300, maxUs: 2000 };
const state: Snapshot = {
  revision: 1, state: "ready", paused: false, uptimeMs: 1000, endpoints: [keys, ...outs],
  routes: routes.map((r, i) => ({ id: r.id, state: i === 0 ? "muted" : i === 4 ? "disabled" : "active", detail: "", cyclic: false, counters: { sent: 20558 * (i % 3), filtered: i, overflow: 0, failed: 0 }, sourceCandidates: [], destinationCandidates: [] })),
  backends: [{ id: "winmm", name: "Legacy MIDI 1.0 (WinMM)", state: "ready", detail: "Opens existing devices.", version: null, capabilities: { midi1Io: true } }, { id: "wms", name: "Windows MIDI Services", state: "unsupportedOs", detail: "Needs Windows 11.", version: null, capabilities: null }],
  counters: { messages_received_total: 5000, messages_sent_total: 24000 }, latency: timing, routeLatency: {},
  stages: { ingressWait: timing, processing: timing, guard: timing, filterAndMapping: timing },
  outputs: outs.map((o, i) => ({ endpoint: o.id, name: o.name, sends: 1000 + i, slowSends: i, dropped: 0, queueHighWater: i * 7, wait: timing, send: timing, failed: i, queueLength: i === 1 ? 612 : 0, queueCapacity: 2048, oldestAgeUs: i === 1 ? 1_500_000 : 0, state: i === 1 ? "critical" as const : "normal" as const })),
  queues: { ingressCapacity: 8192, ingressHighWater: 8, outputCapacity: 2048, outputHighWater: 75 }, errors: [], recorder: { recording: false, playing: false, events: 0, durationMs: 0, full: false },
  activeNotes: 3, virtualProvider: false, publishedPorts: [], loadWarning: null, staleDevices: [],
  config: { schemaVersion: 1, activeProfileId: "p", presets: [], backendPreferences: { selection: "automatic" }, profiles: [{ id: "p", name: "Default", ports: [], routes, restore: "restore" }],
    settings: { theme: (q.get("theme") as "dark") ?? "dark", fontFamily: "segoeUi", cornerRadiusPx: 10, titleBar: "system", windowControls: "right", sidebarCollapsed: false, closeToTray: true, closeNoticeShown: true, startAtLogin: false, startMinimized: false, reduceMotion: "system", maxSysexBytes: 65536, rateLimitPerSec: 3000, hopLimit: 8, monitorEnabled: true, monitorHistory: 2000, monitorRatePerSec: 1000, portWarningThreshold: 16 } },
};

const calls: Record<string, number> = {};
const listeners = new Map<string, Set<(v: unknown) => void>>();
let seq = 0;
let note = 60;
const api: Api = {
  call: async <T,>(command: string) => {
    calls[command] = (calls[command] ?? 0) + 1;
    if (command === "snapshot") return structuredClone({ ...state, revision: ++seq }) as T;
    if (command === "note_activity") {
      note = 48 + ((note + 5) % 30);
      return [{ source: "i1", held: [note, note + 4], struck: [], lastNote: note, velocity: 83, count: seq }] as T;
    }
    if (command === "diagnostics_report") return JSON.stringify({ windows: { name: "Windows 10", displayVersion: "22H2", major: 10, minor: 0, build: 19045, arch: "AMD64", processX64: true } }) as T;
    if (command === "monitor_fetch") {
      const rows: MonitorRow[] = Array.from({ length: 200 }, () => ({ seq: ++seq, timeMs: Date.now(), kind: "ingress", endpoint: "ST-50", route: null, channel: 1, messageClass: "noteOn", summary: "Note On C4 (60) vel 100", bytes: [144, 60, 100], length: 3, status: "received" }));
      return { rows, lastSeq: seq, sampledTotal: 0, enabled: true } as T;
    }
    if (command === "preview") return { input: { bytes: [144, 60, 100], summary: "Note On" }, steps: [], outputs: [], blockedAt: null, blockedRule: null } as T;
    return undefined as T;
  },
  on: (event, handler) => {
    const set = listeners.get(event) ?? new Set();
    set.add(handler);
    listeners.set(event, set);
    return () => set.delete(handler);
  },
};

// Hooks the checks read; timers are counted to find ones that are never cleared.
const intervals = new Set<number>();
const realSet = window.setInterval.bind(window);
const realClear = window.clearInterval.bind(window);
window.setInterval = ((fn: TimerHandler, ms?: number) => { const id = realSet(fn, ms); intervals.add(id); return id; }) as typeof window.setInterval;
window.clearInterval = ((id?: number) => { if (id !== undefined) intervals.delete(id); realClear(id); }) as typeof window.clearInterval;
Object.assign(window, {
  probe: {
    calls,
    intervals: () => intervals.size,
    listeners: () => [...listeners.values()].reduce((n, s) => n + s.size, 0),
    visibility: (shown: boolean) => listeners.get("window-visibility")?.forEach((h) => h(shown)),
  },
});
createRoot(document.getElementById("root")!).render(<App api={api} />);
