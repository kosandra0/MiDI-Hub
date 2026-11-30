import { useEffect, useRef, useState } from "react";
import { useApp } from "../app/context";
import type { Settings as Values } from "../app/types";
import { Badge, Card, Check, Field, Page } from "../components/ui";

interface Windows { name: string; displayVersion: string; major: number; minor: number; build: number; arch: string; processX64: boolean }

/** A number saved when the field is left, so partial typing is not applied. */
function Limit({ label, hint, value, min, max, onSave }: { label: string; hint?: string; value: number; min: number; max: number; onSave: (v: number) => void }) {
  return (
    <Field label={label} hint={hint ?? `${min}–${max}`}>
      <input key={value} type="number" defaultValue={value} min={min} max={max}
        onBlur={(e) => {
          const v = Math.round(Number(e.target.value));
          if (v >= min && v <= max && v !== value) onSave(v);
          else e.target.value = String(value);
        }} />
    </Field>
  );
}

/** Previews while dragging and saves once, on release. Saving on every step
 * made the thumb jump back to the last saved value. */
function Rounding({ value, onSave }: { value: number; onSave: (v: number) => Promise<unknown> }) {
  const [draft, setDraft] = useState<number | null>(null);
  const pending = useRef<number | null>(null);
  useEffect(() => () => { document.documentElement.style.removeProperty("--radius-preview"); }, []);
  const commit = () => {
    const next = pending.current;
    if (next === null) return;
    pending.current = null;
    void onSave(next).finally(() => {
      if (pending.current !== null) return;
      setDraft(null);
      document.documentElement.style.removeProperty("--radius-preview");
    });
  };
  const shown = draft ?? value;
  return (
    <Field label={`Corner rounding: ${shown} px`}>
      <input type="range" min={0} max={24} value={shown} onPointerUp={commit} onKeyUp={commit} onBlur={commit}
        onChange={(e) => {
          const v = Number(e.target.value);
          pending.current = v;
          setDraft(v);
          document.documentElement.style.setProperty("--radius-preview", `${v}px`);
        }} />
    </Field>
  );
}

export function Settings() {
  const { api, snapshot, run } = useApp();
  const s = snapshot.config.settings;
  const [os, setOs] = useState<Windows | null>(null);
  useEffect(() => {
    api.call<string>("diagnostics_report").then((r) => setOs(JSON.parse(r).windows), () => {});
  }, [api]);
  const save = (patch: Partial<Values>) => void run("save_settings", { settings: { ...s, ...patch } });
  const choice = <K extends keyof Values>(label: string, key: K, options: [Values[K], string][]) => (
    <Field label={label}>
      <select value={String(s[key])} onChange={(e) => save({ [key]: e.target.value } as Partial<Values>)}>
        {options.map(([v, text]) => <option key={String(v)} value={String(v)}>{text}</option>)}
      </select>
    </Field>
  );
  const wms = snapshot.backends.find((b) => b.id === "wms");

  return (
    <Page title="Settings" description="Appearance, startup behaviour, MIDI system and safety limits.">
      <Card title="MIDI system">
        {os && <p>{os.name} {os.displayVersion} (version {os.major}.{os.minor}, build {os.build}), {os.arch}. MIDI Hub process: {os.processX64 ? "x64" : "not x64"}.</p>}
        <ul className="list">
          {snapshot.backends.map((b) => <li key={b.id}><span>{b.name}<div className="muted">{b.detail}</div></span><Badge state={b.state} /></li>)}
        </ul>
        <Field label="Backend selection" hint="A change applies immediately; unavailable systems cannot be chosen.">
          <select value={snapshot.config.backendPreferences.selection} onChange={(e) => void run("set_backend_selection", { selection: e.target.value })}>
            <option value="automatic">Automatic (recommended)</option>
            <option value="legacy">Legacy MIDI 1.0</option>
            {wms?.state === "ready" && <option value="windowsMidiServices">Windows MIDI Services</option>}
            {snapshot.virtualProvider && <option value="thirdParty">Third-party provider (licensed optional component)</option>}
          </select>
        </Field>
      </Card>
      <Card title="Appearance">
        <div className="grid three">
          {choice("Theme", "theme", [["system", "System"], ["light", "Light"], ["dark", "Dark"]])}
          {choice("Font", "fontFamily", [["segoeUi", "Segoe UI"], ["calibri", "Calibri"], ["verdana", "Verdana"], ["georgia", "Georgia"], ["consolas", "Consolas"]])}
          <Rounding value={s.cornerRadiusPx} onSave={(cornerRadiusPx) => run("save_settings", { settings: { ...s, cornerRadiusPx } })} />
          {choice("Title bar", "titleBar", [["system", "Windows standard (most reliable)"], ["standard", "Standard"], ["compact", "Compact"], ["centered", "Centred"], ["minimal", "Minimal"], ["tall", "Tall"], ["quiet", "Quiet"]])}
          {s.titleBar !== "system" && choice("Window buttons", "windowControls", [["right", "Right"], ["left", "Left"]])}
          {choice("Animation", "reduceMotion", [["system", "Follow Windows (off in light theme)"], ["reduced", "Off"], ["full", "On"]])}
        </div>
        <Check label="Collapse the sidebar" checked={s.sidebarCollapsed} onChange={(sidebarCollapsed) => save({ sidebarCollapsed })} />
      </Card>
      <Card title="Startup and background">
        <Check label="Close to tray (routing continues when the window is closed)" checked={s.closeToTray} onChange={(closeToTray) => save({ closeToTray })} />
        <Check label="Start MIDI Hub when I sign in to Windows" checked={s.startAtLogin} onChange={(startAtLogin) => save({ startAtLogin })} />
        <Check label="Start minimised to tray" checked={s.startMinimized} onChange={(startMinimized) => save({ startMinimized })} />
        <button type="button" className="danger" onClick={() => void run("quit")}>Exit and stop routing</button>
      </Card>
      <Card title="Safety and monitor limits">
        <div className="grid three">
          <Limit label="Largest SysEx (bytes)" value={s.maxSysexBytes} min={256} max={1048576} onSave={(maxSysexBytes) => save({ maxSysexBytes })} />
          <Limit label="Flood limit (messages/s per route)" value={s.rateLimitPerSec} min={100} max={100000} onSave={(rateLimitPerSec) => save({ rateLimitPerSec })} />
          <Limit label="Internal hop limit" value={s.hopLimit} min={1} max={128} onSave={(hopLimit) => save({ hopLimit })} />
          <Limit label="Monitor history (rows)" value={s.monitorHistory} min={100} max={20000} onSave={(monitorHistory) => save({ monitorHistory })} />
          <Limit label="Monitor capture (rows/s)" value={s.monitorRatePerSec} min={50} max={10000} onSave={(monitorRatePerSec) => save({ monitorRatePerSec })} />
          <Limit label="Warn after this many ports" value={s.portWarningThreshold} min={1} max={128} onSave={(portWarningThreshold) => save({ portWarningThreshold })} />
        </div>
      </Card>
      <Card title="About">
        <p><strong>MIDI Hub 1.0.0</strong><br />Local only: no account, telemetry or network connections. MIDI Hub is not affiliated with loopMIDI, MIDI-OX or their authors.</p>
      </Card>
    </Page>
  );
}
