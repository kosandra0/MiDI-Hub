// Display helpers. Message processing itself happens only in the Rust engine.
import type { Endpoint, MappingRule, Route } from "./types";

const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
export const noteName = (n: number) => `${NAMES[n % 12]}${Math.floor(n / 12) - 1}`;
export const hex = (bytes: number[]) => bytes.map((b) => b.toString(16).toUpperCase().padStart(2, "0")).join(" ");

export function parseHex(text: string): number[] | null {
  const parts = text.trim().split(/[\s,]+/).filter(Boolean);
  if (!parts.length || parts.some((p) => !/^[0-9a-f]{1,2}$/i.test(p))) return null;
  return parts.map((p) => parseInt(p, 16));
}

/** "1, 5, 60-72" to a number list; null if anything is out of range. */
export function parseList(text: string, min: number, max: number): number[] | null {
  const out = new Set<number>();
  for (const part of text.split(",").map((p) => p.trim()).filter(Boolean)) {
    const m = part.match(/^(\d+)(?:\s*-\s*(\d+))?$/);
    if (!m) return null;
    const a = Number(m[1]);
    const b = m[2] === undefined ? a : Number(m[2]);
    if (a < min || b > max || a > b) return null;
    for (let v = a; v <= b; v++) out.add(v);
  }
  return [...out].sort((x, y) => x - y);
}

export function formatList(values: number[] = []): string {
  const parts: string[] = [];
  for (let i = 0; i < values.length; i++) {
    let j = i;
    while (values[j + 1] === values[j] + 1) j++;
    parts.push(j > i + 1 ? `${values[i]}-${values[j]}` : values.slice(i, j + 1).join(", "));
    i = j;
  }
  return parts.join(", ");
}

export const newRuleId = () => `rule-${crypto.randomUUID()}`;

/** Windows' built-in software synth: routes into it are what the PC plays aloud. */
export const PC_SYNTH = "Microsoft GS Wavetable Synth";

export function emptyRoute(source?: Endpoint, destination?: Endpoint): Route {
  const ref = (e?: Endpoint) => (e ? { id: e.id, name: e.name } : { id: "", name: "" });
  return {
    id: "",
    name: "",
    source: ref(source),
    destination: ref(destination),
    enabled: true,
    muted: false,
    filter: { mode: "blockList", rules: [] },
    mappings: [],
    postFilter: { mode: "blockList", rules: [] },
    channelMask: 0xffff,
    delayMs: 0,
    allowCycle: false,
    createdMs: 0,
    modifiedMs: 0,
  };
}

export const newMapping = (): MappingRule => ({
  id: newRuleId(),
  name: "New rule",
  enabled: true,
  conditions: {},
  action: { type: "transpose", semitones: 0 },
  onNoMatch: "pass",
});

export function formatAge(ms: number | null, now = Date.now()): string {
  if (ms === null) return "—";
  const s = Math.max(0, Math.round((now - ms) / 1000));
  return s < 60 ? `${s} s ago` : s < 3600 ? `${Math.floor(s / 60)} min ago` : new Date(ms).toLocaleTimeString();
}

export const formatUs = (us: number) => (us < 1000 ? `${us} µs` : `${(us / 1000).toFixed(2)} ms`);

/** Quote CSV cells and neutralise spreadsheet formula prefixes. */
export function csvCell(value: unknown): string {
  let s = String(value ?? "");
  if (/^[=+\-@\t\r]/.test(s)) s = `'${s}`;
  return `"${s.replaceAll('"', '""')}"`;
}
