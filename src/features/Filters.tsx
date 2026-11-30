import { newRuleId } from "../app/midi";
import type { FilterChain, FilterRule } from "../app/types";
import { CriteriaEditor } from "../components/CriteriaEditor";
import { RouteDraft } from "../components/RouteDraft";
import { Card, Check, Empty, Field, Page } from "../components/ui";

export function move<T>(list: T[], from: number, by: number): T[] {
  const to = from + by;
  if (to < 0 || to >= list.length) return list;
  const next = [...list];
  [next[from], next[to]] = [next[to], next[from]];
  return next;
}

function Chain({ title, value, onChange }: { title: string; value: FilterChain; onChange: (v: FilterChain) => void }) {
  const set = (rules: FilterRule[]) => onChange({ ...value, rules });
  const add = () => set([...value.rules, { id: newRuleId(), name: "New rule", enabled: true, action: value.mode === "blockList" ? "block" : "pass", criteria: {} }]);
  return (
    <Card title={title} actions={<button type="button" onClick={add}>Add rule</button>}>
      <Field label="When no rule matches">
        <select value={value.mode} onChange={(e) => onChange({ ...value, mode: e.target.value as FilterChain["mode"] })}>
          <option value="blockList">Pass the message (block list)</option>
          <option value="allowList">Block the message (allow list)</option>
        </select>
      </Field>
      {value.rules.length === 0 && <Empty title="No rules">The first matching rule decides; rules are checked top to bottom.</Empty>}
      {value.rules.map((rule, i) => {
        const patch = (p: Partial<FilterRule>) => set(value.rules.map((r, j) => (j === i ? { ...r, ...p } : r)));
        return (
          <details key={rule.id} className="rule">
            <summary>
              {i + 1}. {rule.name || "Unnamed rule"} — {rule.action === "block" ? "Block" : "Pass"}
              {!rule.enabled && " (off)"}
            </summary>
            <div className="row wrap end">
              <Field label="Name"><input value={rule.name} maxLength={80} onChange={(e) => patch({ name: e.target.value })} /></Field>
              <Field label="Matching messages">
                <select value={rule.action} onChange={(e) => patch({ action: e.target.value as FilterRule["action"] })}>
                  <option value="block">Block</option>
                  <option value="pass">Pass</option>
                </select>
              </Field>
              <Check label="Enabled" checked={rule.enabled} onChange={(enabled) => patch({ enabled })} />
              <button type="button" disabled={i === 0} onClick={() => set(move(value.rules, i, -1))}>Move up</button>
              <button type="button" disabled={i === value.rules.length - 1} onClick={() => set(move(value.rules, i, 1))}>Move down</button>
              <button type="button" className="danger" onClick={() => set(value.rules.filter((_, j) => j !== i))}>Remove</button>
            </div>
            <CriteriaEditor value={rule.criteria} onChange={(criteria) => patch({ criteria })} />
          </details>
        );
      })}
    </Card>
  );
}

export function Filters() {
  return (
    <Page title="Filters" description="Choose which messages a route passes, before and after mapping.">
      <RouteDraft>
        {(route, change) => (
          <>
            <Chain title="Input filter (before mapping)" value={route.filter} onChange={(filter) => change({ ...route, filter })} />
            <Chain title="Output filter (after mapping)" value={route.postFilter} onChange={(postFilter) => change({ ...route, postFilter })} />
          </>
        )}
      </RouteDraft>
    </Page>
  );
}
