import { useRef, useState } from "react";
import { useApp } from "../app/context";
import { emptyRoute } from "../app/midi";
import type { Direction, Endpoint, EndpointRef, Route } from "../app/types";
import { PatchBay } from "../components/PatchBay";
import { Badge, Check, Dialog, Empty, Field, NumberInput, Page } from "../components/ui";

const BUS = "__bus__";

function EndpointSelect({ label, direction, value, onChange }: { label: string; direction: Direction; value: EndpointRef; onChange: (v: EndpointRef) => void }) {
  const { snapshot } = useApp();
  const list = snapshot.endpoints.filter((e) => e.direction === direction);
  const isNewBus = value.id.startsWith("bus:") && !list.some((e) => e.id === value.id);
  const missing = value.id && !isNewBus && !list.some((e) => e.id === value.id);
  const group = (kind: Endpoint["kind"], title: string) => {
    const items = list.filter((e) => e.kind === kind);
    return items.length ? (
      <optgroup label={title}>
        {items.map((e) => <option key={e.id} value={e.id}>{e.name}{e.ambiguous ? " (identical device — cannot be resolved)" : ""}</option>)}
      </optgroup>
    ) : null;
  };
  return (
    <>
      <Field label={label} hint={direction === "source" ? "MIDI Hub receives from this" : "MIDI Hub sends to this"}>
        <select
          value={isNewBus ? BUS : value.id}
          onChange={(e) => {
            const id = e.target.value;
            if (id === BUS) return onChange({ id: "bus:", name: "" });
            const found = list.find((x) => x.id === id);
            onChange(found ? { id: found.id, name: found.name } : { id: "", name: "" });
          }}
        >
          <option value="">Choose…</option>
          {missing && <option value={value.id}>{value.name} (not present)</option>}
          {group("system", "Devices")}
          {group("virtual", "MIDI Hub virtual ports")}
          {group("internal", "Internal buses (not visible to other apps)")}
          <option value={BUS}>New internal bus…</option>
        </select>
      </Field>
      {isNewBus && (
        <Field label="Bus name">
          <input
            value={value.name}
            maxLength={40}
            onChange={(e) => onChange({ id: `bus:${e.target.value.trim().toLowerCase().replace(/\s+/g, "-")}`, name: e.target.value })}
          />
        </Field>
      )}
    </>
  );
}

export function RouteDialog({ initial, onClose }: { initial: Route; onClose: () => void }) {
  const { api, run, confirm, report } = useApp();
  const [route, setRoute] = useState(initial);
  const [busy, setBusy] = useState(false);
  const set = (patch: Partial<Route>) => setRoute({ ...route, ...patch });
  const complete = route.source.id.replace("bus:", "") && route.destination.id.replace("bus:", "");

  async function save() {
    setBusy(true);
    const name = route.name.trim() || `${route.source.name} → ${route.destination.name}`.slice(0, 80);
    const candidate = { ...route, name };
    try {
      await api.call("save_route", { route: candidate });
      await run("refresh");
      onClose();
    } catch (e) {
      const error = e as { code?: string; message: string };
      if (error.code === "ROUTE_CYCLE_WARNING") {
        const accepted = await confirm({
          title: "This route creates a loop",
          body: `${error.message}. A loop can flood devices. The safety breaker mutes it if messages run away.`,
          action: "Enable the loop anyway",
        });
        if (accepted && (await run("save_route", { route: { ...candidate, allowCycle: true } })).ok) onClose();
      } else {
        report(e as never);
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog title={initial.id ? "Edit route" : "New route"} onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <Field label="Name"><input value={route.name} maxLength={80} placeholder="Automatic" onChange={(e) => set({ name: e.target.value })} /></Field>
        <EndpointSelect label="Source" direction="source" value={route.source} onChange={(source) => set({ source })} />
        <EndpointSelect label="Destination" direction="destination" value={route.destination} onChange={(destination) => set({ destination })} />
        <p className="path" aria-label="Path preview">
          {route.source.name || "source"} → filters → mapping → {route.destination.name || "destination"}
        </p>
        <fieldset className="chips">
          <legend>Channels allowed through</legend>
          {Array.from({ length: 16 }, (_, i) => (
            <label key={i} className="chip">
              <input type="checkbox" checked={(route.channelMask & (1 << i)) !== 0} onChange={(e) => set({ channelMask: e.target.checked ? route.channelMask | (1 << i) : route.channelMask & ~(1 << i) })} />
              {i + 1}
            </label>
          ))}
        </fieldset>
        <Field label="Delay (ms)" hint="0 sends immediately. Delayed messages are cancelled if the route stops.">
          <NumberInput value={route.delayMs} min={0} max={10000} onChange={(delayMs) => set({ delayMs })} />
        </Field>
        <Check label="Enabled" checked={route.enabled} onChange={(enabled) => set({ enabled })} />
        <div className="row end-actions">
          <button type="button" onClick={onClose}>Cancel</button>
          <button type="submit" className="primary" disabled={!complete || busy}>{busy ? "Saving…" : "Save route"}</button>
        </div>
      </form>
    </Dialog>
  );
}

export function Routing() {
  const { snapshot, run, confirm, notify } = useApp();
  const [editing, setEditing] = useState<Route | null>(null);
  const routes = snapshot.config.profiles.find((p) => p.id === snapshot.config.activeProfileId)?.routes ?? [];
  const status = new Map(snapshot.routes.map((s) => [s.id, s]));
  const undo = useRef<() => void>(() => {});

  async function remove(route: Route) {
    if (!(await confirm({ title: "Delete route?", body: route.name, action: "Delete" }))) return;
    if ((await run("delete_route", { id: route.id })).ok) {
      undo.current = () => void run("save_route", { route });
      notify(`Deleted “${route.name}”.`, () => undo.current());
    }
  }
  async function toggle(route: Route, enabled: boolean) {
    const first = await run("set_route_enabled", { id: route.id, enabled, acknowledgeLoop: false });
    if (!first.ok && first.error.code === "ROUTE_CYCLE_WARNING") {
      if (await confirm({ title: "This route creates a loop", body: first.error.message, action: "Enable the loop anyway" }))
        await run("set_route_enabled", { id: route.id, enabled, acknowledgeLoop: true });
    }
  }

  return (
    <Page title="Routing" description="Each cable is one connection from a source to a destination."
      actions={<button type="button" className="primary" onClick={() => setEditing(emptyRoute())}>New route</button>}>
      {routes.length === 0 ? (
        <Empty title="No routes yet">Create a route to forward MIDI from a source to a destination. Nothing connects until you save it.</Empty>
      ) : (
        <PatchBay routes={routes} status={status}>
          {(r, s) => (
            <div className="route">
              <div className="route-head">
                <input type="checkbox" className="toggle" aria-label={`Enable ${r.name}`} checked={r.enabled} onChange={(e) => void toggle(r, e.target.checked)} />
                <div className="route-name">
                  <strong>{r.destination.name}</strong>
                  <span className="muted">{r.name}{r.delayMs ? `, ${r.delayMs} ms delay` : ""}{s?.cyclic ? ", loop" : ""}</span>
                </div>
                <Badge state={s?.state ?? "disabled"} />
              </div>
              {s?.detail && <div className="muted">{s.detail}</div>}
              {s && (["source", "destination"] as const).flatMap((end) =>
                (end === "source" ? s.sourceCandidates : s.destinationCandidates).map((c) => (
                  <button key={end + c.id} type="button" className="link"
                    onClick={() => void run("save_route", { route: { ...r, [end]: { id: c.id, name: c.name } } })}>
                    Use present “{c.name}” as {end}
                  </button>
                )))}
              <div className="route-foot">
                <span className="counts muted">{s?.counters.sent ?? 0} sent, {s?.counters.filtered ?? 0} filtered, {(s?.counters.failed ?? 0) + (s?.counters.overflow ?? 0)} lost</span>
                <div className="row wrap">
                  {s?.state === "tripped" && <button type="button" className="small primary" onClick={() => void run("reset_breaker", { id: r.id })}>Reset breaker</button>}
                  <button type="button" className="small" onClick={() => void run("set_route_muted", { id: r.id, muted: !r.muted })}>{r.muted ? "Unmute" : "Mute"}</button>
                  <button type="button" className="small" onClick={() => setEditing(r)}>Edit</button>
                  <button type="button" className="small" onClick={() => setEditing({ ...r, id: "", name: `${r.name} copy`.slice(0, 80), enabled: false })}>Duplicate</button>
                  <button type="button" className="small" onClick={() => void run("panic_stop", { route: r.id })}>Panic</button>
                  <button type="button" className="small danger" onClick={() => void remove(r)}>Delete</button>
                </div>
              </div>
            </div>
          )}
        </PatchBay>
      )}
      {editing && <RouteDialog initial={editing} onClose={() => setEditing(null)} />}
    </Page>
  );
}
