import { useState } from "react";
import { formatList, hex, parseHex, parseList } from "../app/midi";
import type { Criteria, MessageClass, Range } from "../app/types";
import { Field } from "./ui";

export const CLASS_LABELS: Record<MessageClass, string> = {
  noteOn: "Note On",
  noteOff: "Note Off",
  polyAftertouch: "Poly Aftertouch",
  controlChange: "Control Change",
  programChange: "Program Change",
  channelPressure: "Channel Pressure",
  pitchBend: "Pitch Bend",
  systemCommon: "System Common",
  systemRealTime: "Real-Time",
  sysex: "SysEx",
  unknown: "Unknown",
};

function ListInput({ label, value, min, max, onChange }: { label: string; value: number[] | undefined; min: number; max: number; onChange: (v: number[]) => void }) {
  const [text, setText] = useState(() => formatList(value));
  const parsed = parseList(text, min, max);
  return (
    <Field label={label} hint={parsed ? undefined : `Use numbers ${min}-${max}, e.g. 1, 5-8`}>
      <input
        value={text}
        placeholder="any"
        aria-invalid={!parsed}
        onChange={(e) => {
          setText(e.target.value);
          const next = parseList(e.target.value, min, max);
          if (next) onChange(next);
        }}
      />
    </Field>
  );
}

function RangeInput({ label, value, max, onChange }: { label: string; value: Range | null | undefined; max: number; onChange: (v: Range | null) => void }) {
  const set = (key: "min" | "max", text: string) => {
    if (text === "") return onChange(null);
    const n = Math.min(max, Math.max(0, Math.round(Number(text))));
    const next = { min: value?.min ?? 0, max: value?.max ?? max, [key]: n };
    onChange({ min: Math.min(next.min, next.max), max: Math.max(next.min, next.max) });
  };
  return (
    <fieldset className="range">
      <legend>{label}</legend>
      <input type="number" aria-label={`${label} minimum`} placeholder="min" min={0} max={max} value={value?.min ?? ""} onChange={(e) => set("min", e.target.value)} />
      <span aria-hidden="true">–</span>
      <input type="number" aria-label={`${label} maximum`} placeholder="max" min={0} max={max} value={value?.max ?? ""} onChange={(e) => set("max", e.target.value)} />
    </fieldset>
  );
}

/** Conditions that must all hold. Empty means "any message". */
export function CriteriaEditor({ value, onChange }: { value: Criteria; onChange: (v: Criteria) => void }) {
  const set = (patch: Partial<Criteria>) => onChange({ ...value, ...patch });
  const classes = value.classes ?? [];
  const [prefix, setPrefix] = useState(() => hex(value.sysexPrefix ?? []));
  return (
    <div className="criteria">
      <fieldset className="chips">
        <legend>Message types (none selected = all)</legend>
        {(Object.keys(CLASS_LABELS) as MessageClass[]).map((c) => (
          <label key={c} className="chip">
            <input type="checkbox" checked={classes.includes(c)} onChange={(e) => set({ classes: e.target.checked ? [...classes, c] : classes.filter((x) => x !== c) })} />
            {CLASS_LABELS[c]}
          </label>
        ))}
      </fieldset>
      <div className="grid three">
        <ListInput label="Channels" value={value.channels} min={1} max={16} onChange={(channels) => set({ channels })} />
        <ListInput label="Only these notes" value={value.notes} min={0} max={127} onChange={(notes) => set({ notes })} />
        <ListInput label="Except these notes" value={value.excludeNotes} min={0} max={127} onChange={(excludeNotes) => set({ excludeNotes })} />
        <RangeInput label="Note range" value={value.noteRange} max={127} onChange={(noteRange) => set({ noteRange })} />
        <RangeInput label="Velocity (Note On)" value={value.velocity} max={127} onChange={(velocity) => set({ velocity })} />
        <ListInput label="Only these CCs" value={value.controllers} min={0} max={127} onChange={(controllers) => set({ controllers })} />
        <ListInput label="Except these CCs" value={value.excludeControllers} min={0} max={127} onChange={(excludeControllers) => set({ excludeControllers })} />
        <RangeInput label="CC value" value={value.ccValue} max={127} onChange={(ccValue) => set({ ccValue })} />
        <RangeInput label="Program (wire)" value={value.program} max={127} onChange={(program) => set({ program })} />
        <RangeInput label="Pitch bend (raw)" value={value.pitch} max={16383} onChange={(pitch) => set({ pitch })} />
        <Field label="SysEx prefix after F0 (hex)">
          <input
            value={prefix}
            placeholder="any"
            onChange={(e) => {
              setPrefix(e.target.value);
              const bytes = e.target.value.trim() ? parseHex(e.target.value) : [];
              if (bytes && bytes.length <= 16 && bytes.every((b) => b < 128)) set({ sysexPrefix: bytes });
            }}
          />
        </Field>
      </div>
    </div>
  );
}
