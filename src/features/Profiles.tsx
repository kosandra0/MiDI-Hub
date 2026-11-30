import { useState } from "react";
import { useApp } from "../app/context";
import type { ImportPreview, Profile } from "../app/types";
import { Badge, Card, Dialog, Field, Page } from "../components/ui";

export function Profiles() {
  const { snapshot, run, confirm, notify } = useApp();
  const [name, setName] = useState("");
  const [rename, setRename] = useState<Profile | null>(null);
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [keyboard, setKeyboard] = useState("");
  const { profiles, activeProfileId } = snapshot.config;

  async function activate(p: Profile) {
    const check = await run<string[]>("preview_switch", { id: p.id });
    if (!check.ok) return;
    const current = profiles.find((x) => x.id === activeProfileId);
    const stopping = current?.routes.filter((r) => r.enabled).length ?? 0;
    const missing = check.value.length
      ? ` Unresolved routes: ${check.value.join(", ")}. The others will run.`
      : " All of its devices are present.";
    const accepted = await confirm({
      title: `Switch to “${p.name}”?`,
      body: `${stopping} running route(s) of the current profile stop.${missing}`,
      action: check.value.length ? "Apply available routes" : "Switch",
    });
    if (accepted) await run("switch_profile", { id: p.id, applyAvailable: true });
  }
  async function create(copyCurrent: boolean) {
    if ((await run("create_profile", { name, copyCurrent })).ok) setName("");
  }
  const inputs = snapshot.endpoints.filter((e) => e.direction === "source" && e.kind === "system");

  return (
    <Page title="Profiles" description="Saved sets of ports, routes, filters and mappings."
      actions={<button type="button" onClick={async () => { const r = await run<ImportPreview | null>("preview_import"); if (r.ok && r.value) setPreview(r.value); }}>Import…</button>}>
      <Card>
        <ul className="list">
          {profiles.map((p) => (
            <li key={p.id}>
              <span>
                <strong>{p.name}</strong> {p.id === activeProfileId && <Badge state="active" />}
                <div className="muted">{p.routes.length} route(s), {p.ports.length} port(s)</div>
              </span>
              <span className="row wrap">
                <select aria-label={`Startup behaviour for ${p.name}`} value={p.restore} onChange={(e) => void run("set_profile_restore", { id: p.id, restore: e.target.value })}>
                  <option value="restore">Start routing</option>
                  <option value="startPaused">Start paused</option>
                </select>
                <button type="button" disabled={p.id === activeProfileId} onClick={() => void activate(p)}>Activate</button>
                <button type="button" onClick={() => setRename(p)}>Rename</button>
                <button type="button" onClick={() => void run<boolean>("export_profile", { id: p.id }).then((r) => r.ok && r.value && notify("Profile exported."))}>Export…</button>
                <button type="button" className="danger" disabled={p.id === activeProfileId}
                  onClick={async () => { if (await confirm({ title: "Delete profile?", body: `${p.name} and its ${p.routes.length} route(s).`, action: "Delete" })) void run("delete_profile", { id: p.id }); }}>
                  Delete
                </button>
              </span>
            </li>
          ))}
        </ul>
      </Card>
      <Card title="New profile">
        <div className="row wrap end">
          <Field label="Name"><input value={name} maxLength={80} onChange={(e) => setName(e.target.value)} /></Field>
          <button type="button" disabled={!name.trim()} onClick={() => void create(false)}>Create empty</button>
          <button type="button" disabled={!name.trim()} onClick={() => void create(true)}>Copy active profile</button>
        </div>
      </Card>
      <Card title="Example: Piano Workspace">
        <p className="muted">Sends one keyboard to four named ports for Piano Logger, Music Lab, BTRP and a browser piano.</p>
        {snapshot.virtualProvider ? (
          <div className="row wrap end">
            <Field label="Keyboard">
              <select value={keyboard} onChange={(e) => setKeyboard(e.target.value)}>
                <option value="">Choose an input…</option>
                {inputs.map((e) => <option key={e.id} value={e.id}>{e.name}</option>)}
              </select>
            </Field>
            <button type="button" disabled={!keyboard} onClick={async () => {
              const source = inputs.find((e) => e.id === keyboard)!;
              const r = await run<string[]>("create_piano_workspace", { source: { id: source.id, name: source.name } });
              if (r.ok) notify(r.value.length ? `Created with problems: ${r.value.join("; ")}` : "Piano Workspace is active.");
            }}>Create workspace</button>
          </div>
        ) : <p>Needs a virtual port provider, which this build does not include.</p>}
      </Card>
      {rename && (
        <Dialog title="Rename profile" onClose={() => setRename(null)}>
          <form onSubmit={async (e) => { e.preventDefault(); const value = new FormData(e.currentTarget).get("name") as string; if ((await run("rename_profile", { id: rename.id, name: value })).ok) setRename(null); }}>
            <Field label="Name"><input name="name" defaultValue={rename.name} maxLength={80} required /></Field>
            <div className="row end-actions"><button type="submit" className="primary">Rename</button></div>
          </form>
        </Dialog>
      )}
      {preview && (
        <Dialog title={`Import “${preview.name}”`} onClose={() => setPreview(null)}>
          <p>Adds a new profile. Nothing is activated.</p>
          <h3>Routes ({preview.routes.length})</h3>
          <ul>{preview.routes.map((r, i) => <li key={i}>{r}</li>)}</ul>
          {preview.ports.length > 0 && <><h3>Ports</h3><p>{preview.ports.join(", ")}</p></>}
          {preview.unresolved.length > 0 && <p className="warn-text">Not present on this PC: {preview.unresolved.join(", ")}</p>}
          {preview.warnings.map((w, i) => <p key={i} className="warn-text">{w}</p>)}
          <div className="row end-actions">
            <button type="button" onClick={() => setPreview(null)}>Cancel</button>
            <button type="button" className="primary" onClick={async () => { if ((await run("apply_import")).ok) { setPreview(null); notify("Profile imported."); } }}>Import profile</button>
          </div>
        </Dialog>
      )}
    </Page>
  );
}
