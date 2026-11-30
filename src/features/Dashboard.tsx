import { useState } from "react";
import { useApp } from "../app/context";
import { emptyRoute, formatUs, PC_SYNTH } from "../app/midi";
import type { Route, Snapshot } from "../app/types";
import { LiveKeys, useNoteActivity } from "../components/LiveKeys";
import { PatchBay } from "../components/PatchBay";
import { Badge, Card, Empty, Page } from "../components/ui";
import { RouteDialog } from "./Routing";

/** Sent messages per second between two snapshots. */
export function useRate(snapshot: Snapshot): number {
  const sent = snapshot.counters.messages_received_total ?? 0;
  const [state, setState] = useState({ at: snapshot.uptimeMs, sent, rate: 0 });
  const elapsed = snapshot.uptimeMs - state.at;
  // Adjusting state during render is React's pattern for derived history.
  if (elapsed >= 900) setState({ at: snapshot.uptimeMs, sent, rate: Math.max(0, Math.round(((sent - state.sent) * 1000) / elapsed)) });
  return state.rate;
}

/** One switch for every route into the PC's own synth. */
function PcSound({ routes, setUp }: { routes: Route[]; setUp: (draft: Route) => void }) {
  const { snapshot, run } = useApp();
  const mine = routes.filter((r) => r.destination.name === PC_SYNTH);
  if (mine.length) {
    const on = mine.some((r) => r.enabled && !r.muted);
    return (
      <button type="button" role="switch" aria-checked={on} aria-label="PC sound" className="switch"
        title="Sound through this PC's speakers. Other programs are not affected."
        onClick={() => void run("set_pc_sound", { on: !on })}>
        <span>PC sound {on ? "on" : "off"}</span><i aria-hidden="true" />
      </button>
    );
  }
  const synth = snapshot.endpoints.find((e) => e.name === PC_SYNTH && e.direction === "destination");
  if (!synth) return null;
  const source = snapshot.endpoints.find((e) => e.id === routes[0]?.source.id) ?? snapshot.endpoints.find((e) => e.direction === "source");
  return <button type="button" onClick={() => setUp(emptyRoute(source, synth))}>Set up PC sound</button>;
}

export function Dashboard({ go }: { go: (page: string) => void }) {
  const { snapshot, run } = useApp();
  const rate = useRate(snapshot);
  const activity = useNoteActivity();
  const [draft, setDraft] = useState<Route | null>(null);
  const profile = snapshot.config.profiles.find((p) => p.id === snapshot.config.activeProfileId);
  const routes = profile?.routes ?? [];
  const status = new Map(snapshot.routes.map((s) => [s.id, s]));
  const active = snapshot.routes.filter((r) => r.state === "active").length;
  const open = snapshot.endpoints.filter((e) => e.open).length;
  const problems = snapshot.routes.filter((r) => ["unresolved", "unavailable", "blocked", "tripped", "degraded"].includes(r.state));
  const lastError = snapshot.errors[snapshot.errors.length - 1];
  const behind = snapshot.outputs.filter((o) => o.state === "delayed" || o.state === "critical");
  const playing = new Set(activity.filter((a) => a.held.length || a.struck.length).map((a) => a.source));
  const headline = snapshot.paused ? "Routing is paused" : routes.length === 0 ? "Nothing routed yet" : problems.length ? "Some routes need attention" : "Routing is running";
  const tone = snapshot.paused || routes.length === 0 ? "idle" : problems.length ? "warn" : "good";
  const figure = (label: string, value: string | number, note: string) => (
    <div className="card stat"><span className="muted">{label}</span><strong>{value}</strong><small className="muted">{note}</small></div>
  );
  return (
    <Page title="Dashboard" description={`Profile “${profile?.name}”`} className="dash">
      {snapshot.loadWarning && <div className="notice" role="alert"><strong>Settings problem:</strong> {snapshot.loadWarning.message}</div>}
      <div className={`card hero ${tone}`}>
        <span className="lamp" aria-hidden="true" />
        <div className="hero-text">
          <h2>{headline}</h2>
          <p className="muted">{active} of {routes.length} routes forwarding</p>
        </div>
        <PcSound routes={routes} setUp={setDraft} />
        <button type="button" onClick={() => void run("set_paused", { paused: !snapshot.paused })}>{snapshot.paused ? "Resume routing" : "Pause routing"}</button>
        <button type="button" className="danger" onClick={() => void run("panic_stop", { route: null })}>Panic</button>
      </div>
      {routes.length === 0 ? (
        <Card title="Get started">
          <p>Connect your keyboard, then create a route from it to another device or a virtual port.</p>
          <button type="button" className="primary" onClick={() => go("Routing")}>Create the first route</button>
        </Card>
      ) : (
        <Card title="Patch bay" actions={<button type="button" className="ghost" onClick={() => go("Routing")}>Edit routes</button>}>
          <PatchBay routes={routes} status={status} playing={playing} compact>
            {(route, s) => (
              <div className="link-body">
                <strong>{route.destination.name}</strong>
                <Badge state={s?.state ?? "disabled"} />
                <button type="button" className="small" aria-label={`${route.muted ? "Unmute" : "Mute"} ${route.destination.name}`}
                  onClick={() => void run("set_route_muted", { id: route.id, muted: !route.muted })}>{route.muted ? "Unmute" : "Mute"}</button>
              </div>
            )}
          </PatchBay>
        </Card>
      )}
      <LiveKeys activity={activity} />
      <div className="grid stats">
        {figure("Messages / second", rate, `${snapshot.counters.messages_sent_total ?? 0} sent since start`)}
        {figure("Delay inside Hub", snapshot.latency.samples ? formatUs(snapshot.latency.medianUs) : "—", snapshot.latency.samples ? `99% under ${formatUs(snapshot.latency.p99Us)}` : "No samples yet")}
        {figure("Open endpoints", open, `${snapshot.endpoints.filter((e) => e.kind === "virtual" && e.direction === "source").length} virtual ports published`)}
      </div>
      <div className="grid two">
        <Card title="Needs attention">
          {problems.length === 0 && !lastError && behind.length === 0 ? <Empty title="All clear" /> : (
            <>
              <ul className="list">
                {behind.map((o) => (
                  <li key={o.endpoint}><span>{o.name} is falling behind<div className="muted">{o.queueLength} messages queued; the next has waited {formatUs(o.oldestAgeUs)}.</div></span><Badge state={o.state} /></li>
                ))}
                {problems.map((p) => (
                  <li key={p.id}><span>{routes.find((r) => r.id === p.id)?.name}<div className="muted">{p.detail}</div></span><Badge state={p.state} /></li>
                ))}
              </ul>
              {lastError && <p><strong>Last error:</strong> {lastError.error.message}{lastError.count > 1 ? ` (×${lastError.count})` : ""}<br /><span className="muted">{lastError.error.nextStep}</span></p>}
              <button type="button" className="link" onClick={() => go("Routing")}>Open routing</button>
            </>
          )}
        </Card>
        <Card title="MIDI system">
          <ul className="list">
            {snapshot.backends.map((b) => <li key={b.id}><span>{b.name}</span><Badge state={b.state} /></li>)}
          </ul>
          <button type="button" className="link" onClick={() => go("Diagnostics")}>Diagnostics</button>
        </Card>
      </div>
      {draft && <RouteDialog initial={draft} onClose={() => setDraft(null)} />}
    </Page>
  );
}
