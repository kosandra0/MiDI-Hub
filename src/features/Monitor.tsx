import { useEffect, useMemo, useRef, useState } from "react";
import { useApp } from "../app/context";
import { csvCell, hex } from "../app/midi";
import type { MessageClass, MonitorBatch, MonitorRow } from "../app/types";
import { CLASS_LABELS } from "../components/CriteriaEditor";
import { Card, Check, Empty, Field, Page } from "../components/ui";

const ROW = 30;
const VIEW = 420;
const MAX_ROWS = 5000;
const REFRESH_MS = 200;

export interface MonitorFilter { kind: string; endpoint: string; channel: string; type: string; search: string }

export function filterRows(rows: MonitorRow[], f: MonitorFilter): MonitorRow[] {
  const q = f.search.trim().toLowerCase();
  return rows.filter(
    (r) =>
      (!f.kind || r.kind === f.kind) &&
      (!f.endpoint || r.endpoint === f.endpoint) &&
      (!f.channel || r.channel === Number(f.channel)) &&
      (!f.type || r.messageClass === f.type) &&
      (!q || `${r.summary} ${r.status} ${hex(r.bytes)}`.toLowerCase().includes(q)),
  );
}

export function Monitor() {
  const { api, snapshot, run, visible, notify } = useApp();
  const [rows, setRows] = useState<MonitorRow[]>([]);
  const [sampled, setSampled] = useState(0);
  const [paused, setPaused] = useState(false);
  const [freeze, setFreeze] = useState(false);
  const [follow, setFollow] = useState(true);
  const [scroll, setScroll] = useState(0);
  const [selected, setSelected] = useState<ReadonlySet<number>>(new Set());
  const [f, setFilter] = useState<MonitorFilter>({ kind: "", endpoint: "", channel: "", type: "", search: "" });
  const after = useRef(0);
  const box = useRef<HTMLDivElement>(null);
  const enabled = snapshot.config.settings.monitorEnabled;

  useEffect(() => {
    if (paused || !visible) return;
    let busy = false;
    let live = true;
    const poll = async () => {
      if (busy) return;
      busy = true;
      try {
        const batch = await api.call<MonitorBatch>("monitor_fetch", { after: after.current, limit: 1000 });
        if (!live) return;
        after.current = batch.lastSeq;
        setSampled(batch.sampledTotal);
        if (batch.rows.length) {
          const error = freeze ? batch.rows.findIndex((r) => r.kind === "error") : -1;
          const added = error >= 0 ? batch.rows.slice(0, error + 1) : batch.rows;
          setRows((old) => [...old, ...added].slice(-MAX_ROWS));
          if (error >= 0) setPaused(true);
        }
      } catch {
        /* the status bar already shows an unreachable engine */
      } finally {
        busy = false;
      }
    };
    void poll();
    const timer = setInterval(poll, REFRESH_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [api, paused, freeze, visible]);

  const shown = useMemo(() => filterRows(rows, f), [rows, f]);
  useEffect(() => {
    if (follow && !paused && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [shown, follow, paused]);

  const names = new Map(snapshot.endpoints.map((e) => [e.id, e.name]));
  const routes = new Map(snapshot.config.profiles.flatMap((p) => p.routes).map((r) => [r.id, r.name]));
  const name = (id: string) => names.get(id) ?? id;
  const first = Math.max(0, Math.floor(scroll / ROW) - 5);
  const last = Math.min(shown.length, first + Math.ceil(VIEW / ROW) + 10);
  const time = (ms: number) => `${new Date(ms).toLocaleTimeString([], { hour12: false })}.${String(ms % 1000).padStart(3, "0")}`;
  const record = (r: MonitorRow) => [time(r.timeMs), r.kind, name(r.endpoint), r.route ? (routes.get(r.route) ?? r.route) : "", r.channel ?? "", r.messageClass ? CLASS_LABELS[r.messageClass] : "", r.summary, hex(r.bytes), r.length, r.status];
  const HEAD = ["time", "direction", "endpoint", "route", "channel", "type", "message", "bytes", "length", "status"];
  const csv = () => [HEAD, ...shown.map(record)].map((r) => r.map(csvCell).join(",")).join("\r\n");
  const json = () => JSON.stringify(shown.map((r) => ({ ...r, endpoint: name(r.endpoint) })), null, 2);
  const select = (field: keyof MonitorFilter) => ({ value: f[field], onChange: (e: { target: { value: string } }) => setFilter({ ...f, [field]: e.target.value }) });
  const inputs = snapshot.endpoints.filter((e) => e.direction === "source" && e.kind !== "internal");

  return (
    <Page title="Monitor" description="A diagnostic view of live traffic. It is not a complete recording and never slows routing."
      actions={<>
        <button type="button" className="primary" onClick={() => setPaused(!paused)}>{paused ? "Resume" : "Pause"}</button>
        <button type="button" onClick={() => { setRows([]); setSelected(new Set()); void run("monitor_clear"); }}>Clear</button>
        <button type="button" disabled={!selected.size} onClick={() => void navigator.clipboard.writeText(rows.filter((r) => selected.has(r.seq)).map((r) => record(r).join("\t")).join("\n")).then(() => notify("Copied."))}>Copy selected</button>
        <button type="button" disabled={!shown.length} onClick={() => void run("export_text", { kind: "monitorCsv", content: csv() })}>Export CSV</button>
        <button type="button" disabled={!shown.length} onClick={() => void run("export_text", { kind: "monitorJson", content: json() })}>Export JSON</button>
      </>}>
      <Card title="Listen to inputs">
        {inputs.length === 0 ? <p className="muted">No MIDI inputs are present.</p> : (
          <div className="row wrap">
            {inputs.map((e) => <Check key={e.id} label={`${e.name}${e.open && !e.listening ? " (routed)" : ""}`} checked={e.listening} onChange={(on) => void run("set_listening", { endpoint: e.id, on })} />)}
          </div>
        )}
      </Card>
      <div className="row wrap end toolbar">
        <Field label="Direction"><select {...select("kind")}><option value="">All</option><option value="ingress">Received</option><option value="egress">Sent</option><option value="filtered">Filtered</option><option value="error">Errors</option></select></Field>
        <Field label="Endpoint"><select {...select("endpoint")}><option value="">All</option>{[...new Set(rows.map((r) => r.endpoint))].map((id) => <option key={id} value={id}>{name(id)}</option>)}</select></Field>
        <Field label="Channel"><select {...select("channel")}><option value="">All</option>{Array.from({ length: 16 }, (_, i) => <option key={i} value={i + 1}>{i + 1}</option>)}</select></Field>
        <Field label="Type"><select {...select("type")}><option value="">All</option>{(Object.keys(CLASS_LABELS) as MessageClass[]).map((c) => <option key={c} value={c}>{CLASS_LABELS[c]}</option>)}</select></Field>
        <Field label="Search"><input type="search" {...select("search")} /></Field>
        <Check label="Follow newest" checked={follow} onChange={setFollow} />
        <Check label="Pause on error" checked={freeze} onChange={setFreeze} />
        <Check label="Capture" checked={enabled} onChange={(monitorEnabled) => void run("save_settings", { settings: { ...snapshot.config.settings, monitorEnabled } })} />
      </div>
      <p className="muted" role="status">
        {shown.length} of {rows.length} rows{paused ? " · display paused" : ""}
        {sampled > 0 ? ` · display sampling: ${sampled} rows not shown (routing was not affected)` : ""}
        {!enabled ? " · capture is off" : ""}
      </p>
      <div className="monitor" role="table" aria-label="MIDI traffic" aria-rowcount={shown.length}>
        <div className="mrow head" role="row">{["Time", "Dir", "Endpoint", "Route", "Ch", "Message", "Bytes", "Status"].map((h) => <span key={h} role="columnheader">{h}</span>)}</div>
        <div ref={box} className="mbody" style={{ height: VIEW }} tabIndex={0} onScroll={(e) => setScroll(e.currentTarget.scrollTop)}>
          {shown.length === 0 ? <Empty title="No traffic yet">Enable a route or listen to an input.</Empty> : (
            <div style={{ height: shown.length * ROW, position: "relative" }}>
              {shown.slice(first, last).map((r, i) => (
                <div key={r.seq} role="row" aria-selected={selected.has(r.seq)} tabIndex={0} className={`mrow ${r.kind}${selected.has(r.seq) ? " selected" : ""}`} style={{ top: (first + i) * ROW }}
                  onClick={() => { const next = new Set(selected); if (!next.delete(r.seq)) next.add(r.seq); setSelected(next); }}
                  onKeyDown={(e) => { if (e.key === " " || e.key === "Enter") { e.preventDefault(); e.currentTarget.click(); } }}>
                  <span role="cell">{time(r.timeMs)}</span>
                  <span role="cell">{r.kind === "ingress" ? "In" : r.kind === "egress" ? "Out" : r.kind === "filtered" ? "Filtered" : "Error"}</span>
                  <span role="cell" title={name(r.endpoint)}>{name(r.endpoint)}</span>
                  <span role="cell">{r.route ? (routes.get(r.route) ?? "") : ""}</span>
                  <span role="cell">{r.channel ?? ""}</span>
                  <span role="cell" title={r.summary}>{r.summary}</span>
                  <span role="cell" title={hex(r.bytes)}><code>{hex(r.bytes)}{r.length > r.bytes.length ? ` … (${r.length})` : ""}</code></span>
                  <span role="cell" title={r.status}>{r.status}</span>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </Page>
  );
}
