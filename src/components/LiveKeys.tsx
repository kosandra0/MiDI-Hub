import { memo, useEffect, useState } from "react";
import { useApp } from "../app/context";
import { noteName } from "../app/midi";
import type { SourceNotes } from "../app/types";

/** About twelve updates a second while notes change, three when quiet. */
const BUSY_MS = 80;
const IDLE_MS = 300;
const LOW = 36;
const HIGH = 96;
const NOTES = Array.from({ length: HIGH - LOW + 1 }, (_, i) => LOW + i);
const BLACK = new Set([1, 3, 6, 8, 10]);
const WHITE_COUNT = NOTES.filter((n) => !BLACK.has(n % 12)).length;

/** Asks what is being played, only while mounted and the window is visible. */
export function useNoteActivity(): SourceNotes[] {
  const { api, visible } = useApp();
  const [notes, setNotes] = useState<SourceNotes[]>([]);
  useEffect(() => {
    if (!visible) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    let seen = "";
    let changed = 0;
    const tick = async () => {
      try {
        const next = (await api.call<SourceNotes[]>("note_activity")) ?? [];
        const text = JSON.stringify(next);
        if (!stopped && text !== seen) {
          seen = text;
          changed = Date.now();
          setNotes(next);
        }
      } catch {
        // The snapshot poll reports an unreachable engine; stay quiet here.
      }
      if (!stopped) timer = setTimeout(tick, Date.now() - changed < 2000 ? BUSY_MS : IDLE_MS);
    };
    void tick();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [api, visible]);
  return notes;
}

const Keyboard = memo(function Keyboard({ lit }: { lit: string }) {
  const on = new Set(lit ? lit.split(",").map(Number) : []);
  const names = [...on].sort((a, b) => a - b).map((n) => noteName(n));
  let white = 0;
  return (
    <div className="keyboard" role="img" aria-label={names.length ? `Live keyboard, sounding ${names.join(", ")}` : "Live keyboard, silent"}>
      {NOTES.map((n) => {
        const black = BLACK.has(n % 12);
        const left = black ? `${(white / WHITE_COUNT) * 100}%` : undefined;
        if (!black) white += 1;
        return <span key={n} data-note={n} data-on={on.has(n) ? "true" : "false"} className={black ? "key black" : "key"} style={left ? { left } : undefined}>{n % 12 === 0 && <small>{noteName(n)}</small>}</span>;
      })}
    </div>
  );
});

export function LiveKeys({ activity }: { activity: SourceNotes[] }) {
  const { snapshot } = useApp();
  const lit = [...new Set(activity.flatMap((a) => [...a.held, ...a.struck]))].sort((a, b) => a - b);
  const held = new Set(activity.flatMap((a) => a.held)).size;
  const current = activity.find((a) => a.held.length || a.struck.length) ?? [...activity].sort((a, b) => b.count - a.count)[0];
  const source = snapshot.endpoints.find((e) => e.id === current?.source)?.name;
  const below = lit.some((n) => n < LOW);
  const above = lit.some((n) => n > HIGH);
  const last = current?.lastNote ?? null;
  return (
    <section className="card keys" aria-label="Live keys">
      <div className="readout">
        <div>
          <span className="muted">Last note</span>
          <strong className="big" data-testid="last-note">{last === null ? "—" : noteName(last)}</strong>
        </div>
        <div><span className="muted">Velocity</span><strong>{last === null ? "—" : current!.velocity}</strong></div>
        <div><span className="muted">Held</span><strong>{held}</strong></div>
        <div><span className="muted">From</span><strong>{last === null ? "Play a key" : (source ?? "—")}</strong></div>
        {(below || above) && <div><span className="muted">Outside this view</span><strong>{below && "← lower "}{above && "higher →"}</strong></div>}
      </div>
      <Keyboard lit={lit.join(",")} />
    </section>
  );
}
