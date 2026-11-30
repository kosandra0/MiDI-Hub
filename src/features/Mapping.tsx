import { useRef, useState } from "react";
import { useApp } from "../app/context";
import { newMapping, newRuleId } from "../app/midi";
import type { Action, Curve, MappingRule, Route, ValueOp } from "../app/types";
import { CriteriaEditor } from "../components/CriteriaEditor";
import { RouteDraft } from "../components/RouteDraft";
import { Card, Check, Empty, Field, NumberInput, Page } from "../components/ui";
import { move } from "./Filters";

const ACTIONS: Record<Action["type"], [string, Action]> = {
  setChannel: ["Change channel", { type: "setChannel", channel: 1 }],
  transpose: ["Transpose notes", { type: "transpose", semitones: 0 }],
  mapNote: ["Map to one note", { type: "mapNote", to: 60 }],
  mapNoteRange: ["Shift a note range", { type: "mapNoteRange", fromLow: 48, toLow: 60 }],
  scaleVelocity: ["Scale / clamp velocity", { type: "scaleVelocity", factor: 1, offset: 0, min: 1, max: 127 }],
  velocityCurve: ["Velocity curve", { type: "velocityCurve", curve: { type: "linear" } }],
  fixedVelocity: ["Fixed velocity", { type: "fixedVelocity", velocity: 100 }],
  mapCc: ["Map Control Change", { type: "mapCc", number: null, value: { type: "keep" } }],
  mapProgram: ["Map Program Change", { type: "mapProgram", program: 0 }],
  pitchBend: ["Adjust pitch bend", { type: "pitchBend", offset: 0, scale: 1 }],
  block: ["Block the message", { type: "block" }],
  duplicate: ["Duplicate the message", { type: "duplicate", count: 1, channel: null, transpose: 12 }],
  normalizeNoteOff: ["Velocity-0 Note On → Note Off", { type: "normalizeNoteOff" }],
};

const VALUE_OPS: Record<ValueOp["type"], [string, ValueOp]> = {
  keep: ["Keep value", { type: "keep" }],
  invert: ["Invert", { type: "invert" }],
  fixed: ["Fixed value", { type: "fixed", value: 64 }],
  offset: ["Offset", { type: "offset", amount: 0 }],
  scale: ["Scale", { type: "scale", factor: 1 }],
  remap: ["Remap range", { type: "remap", inMin: 0, inMax: 127, outMin: 0, outMax: 127 }],
};

const DEFAULT_POINTS: [number, number][] = [[0, 0], [32, 32], [64, 64], [96, 96], [127, 127]];

/** Shape of a curve for display; the engine does the real calculation. */
export function curveValue(curve: Curve, v: number): number {
  const x = v / 127;
  let y: number;
  switch (curve.type) {
    case "linear": y = x; break;
    case "soft": y = x ** 0.65; break;
    case "hard": y = x ** 1.6; break;
    case "exponential": y = Math.expm1(3 * x) / Math.expm1(3); break;
    case "logarithmic": y = Math.log10(1 + 9 * x); break;
    case "custom": {
      const p = curve.points;
      const i = p.findIndex((point) => v <= point[0]);
      if (i === 0) y = p[0][1] / 127;
      else if (i < 0) y = p[p.length - 1][1] / 127;
      else y = (p[i - 1][1] + ((v - p[i - 1][0]) / (p[i][0] - p[i - 1][0])) * (p[i][1] - p[i - 1][1])) / 127;
    }
  }
  return v === 0 ? 0 : Math.min(127, Math.max(1, Math.round(y * 127)));
}

/** Keep a dragged point between its neighbours so output never falls. */
export function movePoint(points: [number, number][], index: number, output: number): [number, number][] {
  const low = points[index - 1]?.[1] ?? 0;
  const high = points[index + 1]?.[1] ?? 127;
  return points.map((p, i) => (i === index ? [p[0], Math.round(Math.min(high, Math.max(low, output)))] : p));
}

function CurveEditor({ curve, onChange }: { curve: Curve; onChange: (c: Curve) => void }) {
  const svg = useRef<SVGSVGElement>(null);
  const [drag, setDrag] = useState<number | null>(null);
  const path = Array.from({ length: 128 }, (_, v) => `${v ? "L" : "M"}${v} ${127 - curveValue(curve, v)}`).join(" ");
  const set = (i: number, value: number) => curve.type === "custom" && onChange({ type: "custom", points: movePoint(curve.points, i, value) });
  return (
    <div className="curve">
      <Field label="Curve">
        <select
          value={curve.type}
          onChange={(e) => {
            const type = e.target.value as Curve["type"];
            onChange(type === "custom" ? { type, points: DEFAULT_POINTS } : { type });
          }}
        >
          {["linear", "soft", "hard", "exponential", "logarithmic", "custom"].map((t) => <option key={t} value={t}>{t[0].toUpperCase() + t.slice(1)}</option>)}
        </select>
      </Field>
      <svg
        ref={svg}
        viewBox="-6 -6 139 139"
        role="group"
        aria-label="Velocity curve: input left to right, output bottom to top"
        onPointerMove={(e) => {
          if (drag === null || !svg.current) return;
          const box = svg.current.getBoundingClientRect();
          set(drag, 127 - (((e.clientY - box.top) / box.height) * 139 - 6));
        }}
        onPointerUp={() => setDrag(null)}
        onPointerLeave={() => setDrag(null)}
      >
        <rect x="0" y="0" width="127" height="127" className="frame" />
        <path d={path} className="line" />
        {curve.type === "custom" &&
          curve.points.map(([x, y], i) => (
            <circle
              key={x}
              cx={x}
              cy={127 - y}
              r="4"
              tabIndex={0}
              role="slider"
              aria-label={`Output for input ${x}`}
              aria-valuemin={0}
              aria-valuemax={127}
              aria-valuenow={y}
              onPointerDown={() => setDrag(i)}
              onKeyDown={(e) => {
                const step = e.shiftKey ? 10 : 1;
                if (e.key === "ArrowUp") set(i, y + step);
                else if (e.key === "ArrowDown") set(i, y - step);
                else return;
                e.preventDefault();
              }}
            />
          ))}
      </svg>
    </div>
  );
}

function ActionFields({ action, onChange }: { action: Action; onChange: (a: Action) => void }) {
  const num = (label: string, value: number, min: number, max: number, set: (v: number) => Action, step = 1) => (
    <Field label={label}><NumberInput value={value} min={min} max={max} step={step} onChange={(v) => onChange(set(v))} /></Field>
  );
  switch (action.type) {
    case "setChannel": return num("Channel", action.channel, 1, 16, (channel) => ({ ...action, channel }));
    case "transpose": return num("Semitones", action.semitones, -127, 127, (semitones) => ({ ...action, semitones }));
    case "mapNote": return num("Target note", action.to, 0, 127, (to) => ({ ...action, to }));
    case "mapNoteRange":
      return <>
        {num("From lowest note", action.fromLow, 0, 127, (fromLow) => ({ ...action, fromLow }))}
        {num("To lowest note", action.toLow, 0, 127, (toLow) => ({ ...action, toLow }))}
      </>;
    case "scaleVelocity":
      return <>
        {num("Multiply by", action.factor, 0, 10, (factor) => ({ ...action, factor }), 0.05)}
        {num("Then add", action.offset, -127, 127, (offset) => ({ ...action, offset }))}
        {num("Minimum", action.min, 0, action.max, (min) => ({ ...action, min }))}
        {num("Maximum", action.max, action.min, 127, (max) => ({ ...action, max }))}
      </>;
    case "velocityCurve": return <CurveEditor curve={action.curve} onChange={(curve) => onChange({ ...action, curve })} />;
    case "fixedVelocity": return num("Velocity", action.velocity, 1, 127, (velocity) => ({ ...action, velocity }));
    case "mapCc": {
      const v = action.value;
      const value = (next: ValueOp): Action => ({ ...action, value: next });
      return <>
        <Field label="New controller number">
          <input type="number" min={0} max={127} placeholder="unchanged" value={action.number ?? ""}
            onChange={(e) => onChange({ ...action, number: e.target.value === "" ? null : Math.min(127, Math.max(0, Math.round(Number(e.target.value)))) })} />
        </Field>
        <Field label="Value">
          <select value={v.type} onChange={(e) => onChange(value(VALUE_OPS[e.target.value as ValueOp["type"]][1]))}>
            {Object.entries(VALUE_OPS).map(([k, [label]]) => <option key={k} value={k}>{label}</option>)}
          </select>
        </Field>
        {v.type === "fixed" && num("Fixed", v.value, 0, 127, (n) => value({ ...v, value: n }))}
        {v.type === "offset" && num("Offset", v.amount, -127, 127, (amount) => value({ ...v, amount }))}
        {v.type === "scale" && num("Factor", v.factor, 0, 10, (factor) => value({ ...v, factor }), 0.05)}
        {v.type === "remap" && <>
          {num("Input from", v.inMin, 0, v.inMax, (inMin) => value({ ...v, inMin }))}
          {num("Input to", v.inMax, v.inMin, 127, (inMax) => value({ ...v, inMax }))}
          {num("Output from", v.outMin, 0, 127, (outMin) => value({ ...v, outMin }))}
          {num("Output to", v.outMax, 0, 127, (outMax) => value({ ...v, outMax }))}
        </>}
      </>;
    }
    case "mapProgram":
      return num(`Program (wire value; shown as ${action.program + 1})`, action.program, 0, 127, (program) => ({ ...action, program }));
    case "pitchBend":
      return <>
        {num("Offset", action.offset, -16383, 16383, (offset) => ({ ...action, offset }))}
        {num("Range scale", action.scale, 0, 10, (scale) => ({ ...action, scale }), 0.05)}
      </>;
    case "duplicate":
      return <>
        {num("Extra copies", action.count, 1, 8, (count) => ({ ...action, count }))}
        {num("Transpose each copy by", action.transpose, -127, 127, (transpose) => ({ ...action, transpose }))}
        <Field label="Copies on channel">
          <select value={action.channel ?? ""} onChange={(e) => onChange({ ...action, channel: e.target.value ? Number(e.target.value) : null })}>
            <option value="">Same channel</option>
            {Array.from({ length: 16 }, (_, i) => <option key={i} value={i + 1}>{i + 1}</option>)}
          </select>
        </Field>
      </>;
    default: return null;
  }
}

function Rules({ route, change }: { route: Route; change: (r: Route) => void }) {
  const { snapshot, run, notify, confirm } = useApp();
  const [presetName, setPresetName] = useState("");
  const rules = route.mappings;
  const set = (mappings: MappingRule[]) => change({ ...route, mappings });
  return (
    <>
      <Card title="Mapping chain (applied top to bottom)" actions={<button type="button" onClick={() => set([...rules, newMapping()])}>Add rule</button>}>
        {rules.length === 0 && <Empty title="No mapping rules">Messages pass through unchanged.</Empty>}
        {rules.map((rule, i) => {
          const patch = (p: Partial<MappingRule>) => set(rules.map((r, j) => (j === i ? { ...r, ...p } : r)));
          return (
            <details key={rule.id} className="rule">
              <summary>{i + 1}. {rule.name || "Unnamed rule"} — {ACTIONS[rule.action.type][0]}{!rule.enabled && " (off)"}</summary>
              <div className="row wrap end">
                <Field label="Name"><input value={rule.name} maxLength={80} onChange={(e) => patch({ name: e.target.value })} /></Field>
                <Field label="Action">
                  <select value={rule.action.type} onChange={(e) => patch({ action: ACTIONS[e.target.value as Action["type"]][1] })}>
                    {Object.entries(ACTIONS).map(([k, [label]]) => <option key={k} value={k}>{label}</option>)}
                  </select>
                </Field>
                <ActionFields action={rule.action} onChange={(action) => patch({ action })} />
              </div>
              <div className="row wrap end">
                <Field label="Messages that do not match">
                  <select value={rule.onNoMatch} onChange={(e) => patch({ onNoMatch: e.target.value as MappingRule["onNoMatch"] })}>
                    <option value="pass">Pass unchanged</option>
                    <option value="block">Block</option>
                  </select>
                </Field>
                <Check label="Enabled" checked={rule.enabled} onChange={(enabled) => patch({ enabled })} />
                <button type="button" disabled={i === 0} onClick={() => set(move(rules, i, -1))}>Move up</button>
                <button type="button" disabled={i === rules.length - 1} onClick={() => set(move(rules, i, 1))}>Move down</button>
                <button type="button" className="danger" onClick={() => set(rules.filter((_, j) => j !== i))}>Remove</button>
              </div>
              <CriteriaEditor value={rule.conditions} onChange={(conditions) => patch({ conditions })} />
            </details>
          );
        })}
      </Card>
      <Card title="Presets">
        <div className="row wrap end">
          <Field label="Save this route's filters and mappings as">
            <input value={presetName} maxLength={80} placeholder="Preset name" onChange={(e) => setPresetName(e.target.value)} />
          </Field>
          <button type="button" disabled={!presetName.trim()}
            onClick={async () => {
              if ((await run("save_preset", { preset: { id: "", name: presetName.trim(), filter: route.filter, mappings: route.mappings } })).ok) {
                setPresetName("");
                notify("Preset saved.");
              }
            }}>
            Save preset
          </button>
        </div>
        <ul className="list">
          {snapshot.config.presets.map((p) => (
            <li key={p.id}>
              <span>{p.name} <span className="muted">({p.mappings.length} mapping, {p.filter.rules.length} filter rules)</span></span>
              <button type="button" onClick={() => change({
                ...route,
                filter: { ...p.filter, rules: p.filter.rules.map((r) => ({ ...r, id: newRuleId() })) },
                mappings: p.mappings.map((r) => ({ ...r, id: newRuleId() })),
              })}>Load into route</button>
              <button type="button" className="danger" onClick={async () => {
                if (await confirm({ title: "Delete preset?", body: p.name, action: "Delete" })) void run("delete_preset", { id: p.id });
              }}>Delete</button>
            </li>
          ))}
        </ul>
      </Card>
    </>
  );
}

export function Mapping() {
  return (
    <Page title="Mapping" description="Transform channels, notes, velocity, controllers, programs and pitch bend.">
      <RouteDraft>{(route, change) => <Rules route={route} change={change} />}</RouteDraft>
    </Page>
  );
}
