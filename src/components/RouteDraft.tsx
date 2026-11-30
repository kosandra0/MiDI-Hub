// Shared by the Mapping and Filters screens: pick a route, edit a copy, preview
// it without sending anything, then save.
import { useEffect, useState, type ReactNode } from "react";
import { useApp } from "../app/context";
import { asError } from "../app/api";
import { hex } from "../app/midi";
import type { Preview, Route } from "../app/types";
import { DEFAULT_MESSAGE, MessageInput } from "./MessageInput";
import { Card, Empty, Field } from "./ui";

const STAGES = { channelMask: "channel mask", inputFilter: "input filter", mapping: "mapping", postFilter: "post filter" };

function PreviewPanel({ draft }: { draft: Route }) {
  const { api } = useApp();
  const [bytes, setBytes] = useState<number[] | null>(DEFAULT_MESSAGE);
  const [result, setResult] = useState<{ preview?: Preview; problem?: string }>({});
  const key = JSON.stringify([draft.filter, draft.mappings, draft.postFilter, draft.channelMask, bytes]);
  useEffect(() => {
    let current = true;
    const [filter, mappings, postFilter, channelMask, message] = JSON.parse(key);
    if (!message) return;
    const route = { ...draft, name: "preview", filter, mappings, postFilter, channelMask, delayMs: 0 };
    api.call<Preview>("preview", { input: { route, bytes: message } }).then(
      (preview) => current && setResult({ preview }),
      (e) => current && setResult({ problem: asError(e).message }),
    );
    return () => {
      current = false;
    };
    // `key` captures every input that affects the preview.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, key]);
  const p = result.preview;
  return (
    <Card title="Preview (nothing is sent)">
      <MessageInput onChange={setBytes} />
      <div aria-live="polite">
        {!bytes && <p className="warn-text">Enter a complete message.</p>}
        {result.problem && <p className="warn-text">{result.problem}</p>}
        {bytes && p && (
          <>
            <p><strong>Input:</strong> {p.input.summary} <code>{hex(p.input.bytes)}</code></p>
            {p.steps.length > 0 && (
              <ol className="steps">
                {p.steps.map((s, i) => (
                  <li key={i}>
                    {s.ruleName || "Unnamed rule"}: {s.matched ? "matched" : "no match"} — <code>{hex(s.before)}</code> →{" "}
                    {s.after.length ? s.after.map((a) => hex(a)).join(" | ") : "removed"}
                  </li>
                ))}
              </ol>
            )}
            {p.blockedAt ? (
              <p className="warn-text">Blocked by the {STAGES[p.blockedAt]}{p.blockedRule ? ` (rule “${p.blockedRule}”)` : ""}. Nothing would be sent.</p>
            ) : (
              <>
                <p><strong>Would send:</strong></p>
                <ul>{p.outputs.map((o, i) => <li key={i}>{o.summary} <code>{hex(o.bytes)}</code></li>)}</ul>
              </>
            )}
          </>
        )}
      </div>
    </Card>
  );
}

export function RouteDraft({ children }: { children: (draft: Route, change: (r: Route) => void) => ReactNode }) {
  const { snapshot, run, notify, confirm } = useApp();
  const routes = snapshot.config.profiles.find((p) => p.id === snapshot.config.activeProfileId)?.routes ?? [];
  const [selected, setSelected] = useState("");
  const [draft, setDraft] = useState<Route | null>(null);
  const saved = routes.find((r) => r.id === selected) ?? routes[0];
  // The copy being edited is only replaced when the user switches routes.
  const current = draft && draft.id === saved?.id ? draft : saved;
  const dirty = !!saved && !!current && JSON.stringify(current) !== JSON.stringify(saved);

  if (!saved || !current) return <Empty title="No routes yet">Create a route on the Routing screen first.</Empty>;
  return (
    <>
      <div className="row wrap end toolbar">
        <Field label="Route">
          <select
            value={saved.id}
            onChange={async (e) => {
              const next = e.target.value;
              if (dirty && !(await confirm({ title: "Discard changes?", body: "The current route has unsaved edits.", action: "Discard" }))) return;
              setDraft(null);
              setSelected(next);
            }}
          >
            {routes.map((r) => <option key={r.id} value={r.id}>{r.name}</option>)}
          </select>
        </Field>
        <button
          type="button"
          className="primary"
          disabled={!dirty}
          onClick={async () => {
            if ((await run("save_route", { route: current })).ok) {
              setDraft(null);
              notify("Route saved.");
            }
          }}
        >
          Save route
        </button>
        <button type="button" disabled={!dirty} onClick={() => setDraft(null)}>Revert</button>
        {dirty && <span className="muted" role="status">Unsaved changes</span>}
      </div>
      <div key={saved.id}>{children(current, setDraft)}</div>
      <PreviewPanel key={`preview-${saved.id}`} draft={current} />
    </>
  );
}
