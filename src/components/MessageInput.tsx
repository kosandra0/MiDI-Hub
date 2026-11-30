import { useState } from "react";
import { hex, noteName, parseHex } from "../app/midi";
import { Field, NumberInput } from "./ui";

const KINDS = {
  noteOn: { label: "Note On", status: 0x90, data: ["Note", "Velocity"] },
  noteOff: { label: "Note Off", status: 0x80, data: ["Note", "Release velocity"] },
  cc: { label: "Control Change", status: 0xb0, data: ["Controller", "Value"] },
  program: { label: "Program Change (wire value)", status: 0xc0, data: ["Program"] },
  pressure: { label: "Channel Pressure", status: 0xd0, data: ["Pressure"] },
  bend: { label: "Pitch Bend", status: 0xe0, data: ["Value (centre 8192)"] },
  clock: { label: "Clock", status: 0xf8, data: [] },
  raw: { label: "Raw bytes", status: 0, data: [] },
} as const;
type Kind = keyof typeof KINDS;

export function buildMessage(kind: Kind, channel: number, a: number, b: number, raw: string): number[] | null {
  const status = KINDS[kind].status;
  if (kind === "raw") return parseHex(raw);
  if (kind === "clock") return [status];
  const first = status | (channel - 1);
  if (kind === "bend") return [first, a & 0x7f, (a >> 7) & 0x7f];
  return KINDS[kind].data.length === 1 ? [first, a] : [first, a, b];
}

/** Sample message editor used by preview and test send. */
export function MessageInput({ onChange }: { onChange: (bytes: number[] | null) => void }) {
  const [state, setState] = useState({ kind: "noteOn" as Kind, channel: 1, a: 60, b: 100, raw: "F0 7E 7F 09 01 F7" });
  const update = (patch: Partial<typeof state>) => {
    const next = { ...state, ...patch };
    setState(next);
    onChange(buildMessage(next.kind, next.channel, next.a, next.b, next.raw));
  };
  const info = KINDS[state.kind];
  const bytes = buildMessage(state.kind, state.channel, state.a, state.b, state.raw);
  return (
    <div className="row wrap end">
      <Field label="Message">
        <select value={state.kind} onChange={(e) => update({ kind: e.target.value as Kind, a: e.target.value === "bend" ? 8192 : 60 })}>
          {Object.entries(KINDS).map(([k, v]) => (
            <option key={k} value={k}>{v.label}</option>
          ))}
        </select>
      </Field>
      {state.kind !== "raw" && state.kind !== "clock" && (
        <Field label="Channel">
          <NumberInput value={state.channel} min={1} max={16} onChange={(channel) => update({ channel })} />
        </Field>
      )}
      {info.data.map((name, i) => (
        <Field key={name} label={name} hint={name === "Note" ? noteName(state.a) : undefined}>
          <NumberInput
            value={i === 0 ? state.a : state.b}
            min={0}
            max={state.kind === "bend" ? 16383 : 127}
            onChange={(v) => update(i === 0 ? { a: v } : { b: v })}
          />
        </Field>
      ))}
      {state.kind === "raw" && (
        <Field label="Hex bytes">
          <input value={state.raw} onChange={(e) => update({ raw: e.target.value })} spellCheck={false} />
        </Field>
      )}
      <code aria-label="Message bytes">{bytes ? hex(bytes) : "invalid"}</code>
    </div>
  );
}

export const DEFAULT_MESSAGE = [0x90, 60, 100];
