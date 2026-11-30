import { useState } from "react";
import { useApp } from "../app/context";
import { formatAge } from "../app/midi";
import type { Endpoint, PortDef } from "../app/types";
import { Badge, Card, Check, Dialog, Empty, Field, Page } from "../components/ui";

const PAGE = 50;
const BLANK: PortDef = { id: "", name: "", description: "", group: "", persistent: true, muted: false };
type Row = Endpoint & { present: boolean };
const FILTERS: Record<string, (r: Row) => boolean> = {
  All: () => true,
  Virtual: (r) => r.kind === "virtual",
  Physical: (r) => r.kind === "system",
  Active: (r) => r.open,
  Inactive: (r) => r.present && !r.open,
  "Input to Hub": (r) => r.direction === "source",
  "Output from Hub": (r) => r.direction === "destination",
  Unavailable: (r) => !r.present || !!r.error,
};

const direction = (e: Row) =>
  e.direction === "source"
    ? { hub: "MIDI Hub receives", apps: e.kind === "virtual" ? "Apps send to it (their MIDI output)" : "Input device" }
    : { hub: "MIDI Hub sends", apps: e.kind === "virtual" ? "Apps receive from it (their MIDI input)" : "Output device" };

export function VirtualPorts() {
  const { snapshot, run, confirm, notify } = useApp();
  const [filter, setFilter] = useState("All");
  const [page, setPage] = useState(0);
  const [form, setForm] = useState<PortDef | null>(null);
  const [rename, setRename] = useState<PortDef | null>(null);
  const [detail, setDetail] = useState<Row | null>(null);
  const [busy, setBusy] = useState(false);
  const profile = snapshot.config.profiles.find((p) => p.id === snapshot.config.activeProfileId)!;

  const missing = new Map<string, Row>();
  for (const r of profile.routes) {
    for (const [end, dir] of [[r.source, "source"], [r.destination, "destination"]] as const) {
      if (!snapshot.endpoints.some((e) => e.id === end.id && e.direction === dir)) {
        missing.set(end.id, { ...end, backend: end.id.split(":")[0], direction: dir, kind: "system", ambiguous: false, open: false, muted: false, listening: false, messages: 0, lastActivityMs: null, error: null, present: false });
      }
    }
  }
  const rows: Row[] = [...snapshot.endpoints.map((e) => ({ ...e, present: true })), ...missing.values()];
  const shown = rows.filter(FILTERS[filter]);
  const pages = Math.max(1, Math.ceil(shown.length / PAGE));
  const current = Math.min(page, pages - 1);

  const portOf = (e: Row) => profile.ports.find((p) => e.id.split(":")[1] === p.id);
  const impact = (id: string) => profile.routes.filter((r) => [r.source.id, r.destination.id].some((x) => x.split(":")[1] === id));
  const copy = (text: string) => void navigator.clipboard.writeText(text).then(() => notify("Copied."));

  async function submit(command: string, args: Record<string, unknown>, done: () => void) {
    setBusy(true);
    const result = await run(command, args);
    setBusy(false);
    if (result.ok) done();
  }
  async function create(port: PortDef) {
    const limit = snapshot.config.settings.portWarningThreshold;
    if (profile.ports.length >= limit && !(await confirm({ title: "Many virtual ports", body: `This profile already has ${profile.ports.length} ports. Each uses system resources.`, action: "Create anyway" }))) return;
    await submit("create_port", { port }, () => setForm(null));
  }
  async function remove(port: PortDef) {
    const routes = impact(port.id);
    const body = routes.length
      ? `Other applications using “${port.name}” lose it. These routes become unresolved: ${routes.map((r) => r.name).join(", ")}.`
      : `Other applications using “${port.name}” lose it.`;
    if (await confirm({ title: `Delete “${port.name}”?`, body, action: "Delete port" })) await run("delete_port", { id: port.id, deleteRoutes: false });
  }

  return (
    <Page title="Virtual Ports" description="Ports and devices Windows offers, and the ports MIDI Hub publishes."
      actions={<>
        <button type="button" onClick={() => void run("refresh")}>Refresh</button>
        {snapshot.virtualProvider && <button type="button" className="primary" onClick={() => setForm(BLANK)}>Create port</button>}
      </>}>
      {!snapshot.virtualProvider && (
        <Card title="This build cannot create virtual ports">
          <p>Publishing a port other programs can see needs a driver that MIDI Hub is not licensed to include. To use virtual ports today, create them in a separately installed loopback tool such as loopMIDI. They appear below as ordinary devices and can be routed like any other.</p>
        </Card>
      )}
      <div className="row wrap" role="group" aria-label="Filter endpoints">
        {Object.keys(FILTERS).map((name) => (
          <button key={name} type="button" className={name === filter ? "tab on" : "tab"} aria-pressed={name === filter} onClick={() => { setFilter(name); setPage(0); }}>
            {name} ({rows.filter(FILTERS[name]).length})
          </button>
        ))}
      </div>
      <Card>
        {shown.length === 0 ? <Empty title="Nothing matches this filter" /> : (
          <div className="scroll">
            <table>
              <thead><tr><th>Name</th><th>Direction</th><th>Type</th><th>State</th><th>Activity</th><th>Actions</th></tr></thead>
              <tbody>
                {shown.slice(current * PAGE, (current + 1) * PAGE).map((e) => {
                  const port = portOf(e);
                  const d = direction(e);
                  return (
                    <tr key={`${e.id}|${e.direction}`}>
                      <td><strong>{e.name}</strong><div className="muted">{port?.group || e.backend}</div></td>
                      <td>{d.hub}<div className="muted">{d.apps}</div></td>
                      <td>{e.kind === "virtual" ? "Virtual" : e.kind === "internal" ? "Internal bus" : "Device"}
                        {port && <div className="muted">{port.persistent ? "Recreated at start" : "This session only"}</div>}
                      </td>
                      <td>{!e.present || e.error ? <Badge state="unavailable" label={e.error ? "Open failed" : "Not present"} />
                        : e.muted ? <Badge state="muted" /> : e.open ? <Badge state="active" label="Open" /> : <Badge state="disabled" label="Idle" />}
                        {e.ambiguous && <div className="warn-text">Identical devices</div>}
                      </td>
                      <td>{e.direction === "source" ? <>{e.messages} msgs<div className="muted">{formatAge(e.lastActivityMs)}</div></> : "—"}</td>
                      <td>
                        <div className="row wrap">
                          <button type="button" onClick={() => setDetail(e)}>Details</button>
                          {port && e.direction === "source" && <>
                            <button type="button" onClick={() => void run("set_port_muted", { id: port.id, muted: !port.muted })}>{port.muted ? "Unmute" : "Mute"}</button>
                            <button type="button" onClick={() => setRename(port)}>Rename</button>
                            <button type="button" onClick={() => setForm({ ...port, id: "", name: `${port.name} 2`.slice(0, 31) })}>Duplicate</button>
                            <button type="button" onClick={() => void run("export_text", { kind: "port", content: JSON.stringify(port, null, 2) })}>Export</button>
                            <button type="button" className="danger" onClick={() => void remove(port)}>Delete</button>
                          </>}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
        {pages > 1 && (
          <div className="row">
            <button type="button" disabled={current === 0} onClick={() => setPage(current - 1)}>Previous</button>
            <span>Page {current + 1} of {pages}</span>
            <button type="button" disabled={current >= pages - 1} onClick={() => setPage(current + 1)}>Next</button>
          </div>
        )}
      </Card>
      {form && (
        <Dialog title="Create virtual port" onClose={() => setForm(null)}>
          <form onSubmit={(e) => { e.preventDefault(); void create(form); }}>
            <Field label="Name" hint="Up to 31 characters; must be unique."><input value={form.name} maxLength={31} required onChange={(e) => setForm({ ...form, name: e.target.value })} /></Field>
            <Field label="Description"><input value={form.description} maxLength={200} onChange={(e) => setForm({ ...form, description: e.target.value })} /></Field>
            <Field label="Group"><input value={form.group} maxLength={80} onChange={(e) => setForm({ ...form, group: e.target.value })} /></Field>
            <Check label="Recreate each time MIDI Hub starts" checked={form.persistent} onChange={(persistent) => setForm({ ...form, persistent })} />
            <p className="muted">Other programs will see a MIDI input and a MIDI output called “{form.name || "…"}”. The port exists only while MIDI Hub is running. Programs that were already open may need a restart to list it.</p>
            <div className="row end-actions">
              <button type="button" onClick={() => setForm(null)}>Cancel</button>
              <button type="submit" className="primary" disabled={busy || !form.name.trim()}>{busy ? "Creating and verifying…" : "Create"}</button>
            </div>
          </form>
        </Dialog>
      )}
      {rename && (
        <Dialog title="Rename port" onClose={() => setRename(null)}>
          <form onSubmit={(e) => { e.preventDefault(); const name = new FormData(e.currentTarget).get("name") as string; void submit("rename_port", { id: rename.id, name }, () => setRename(null)); }}>
            <Field label="New name"><input name="name" defaultValue={rename.name} maxLength={31} required /></Field>
            <p className="muted">The port is removed and created again. Other programs must reconnect, and may need a restart.</p>
            <div className="row end-actions">
              <button type="button" onClick={() => setRename(null)}>Cancel</button>
              <button type="submit" className="primary" disabled={busy}>Rename</button>
            </div>
          </form>
        </Dialog>
      )}
      {detail && (
        <Dialog title={detail.name} onClose={() => setDetail(null)}>
          <dl className="facts">
            <dt>MIDI Hub ID</dt><dd><code>{detail.id}</code></dd>
            <dt>Provider</dt><dd>{detail.backend}</dd>
            <dt>MIDI Hub side</dt><dd>{direction(detail).hub}</dd>
            <dt>Windows side</dt><dd>{direction(detail).apps}</dd>
            <dt>Description</dt><dd>{portOf(detail)?.description || "—"}</dd>
            <dt>Connected clients</dt><dd>Not reported by this backend</dd>
            {detail.error && <><dt>Last error</dt><dd>{detail.error.message}</dd></>}
          </dl>
          <div className="row end-actions">
            <button type="button" onClick={() => copy(detail.name)}>Copy name</button>
            <button type="button" onClick={() => copy(detail.id)}>Copy ID</button>
            {detail.present && detail.direction === "destination" && (
              <button type="button" onClick={() => void run("send_test", { endpoint: detail.id, bytes: [0xb0, 119, 0] })}>Send silent test (CC 119)</button>
            )}
          </div>
        </Dialog>
      )}
    </Page>
  );
}
