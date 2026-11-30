import { useState } from "react";
import { useApp } from "../app/context";
import { formatUs } from "../app/midi";
import { Badge, Card, Dialog, Empty, Page } from "../components/ui";

const words = (key: string) => key.replace(/_total$/, "").replace(/_/g, " ").replace(/([a-z0-9])([A-Z])/g, "$1 $2").toLowerCase();

export function Diagnostics() {
  const { snapshot, run } = useApp();
  const [report, setReport] = useState<string | null>(null);
  const { latency, queues } = snapshot;
  const behind = snapshot.outputs.filter((o) => o.state === "delayed" || o.state === "critical");
  return (
    <Page title="Diagnostics" description="Capabilities, counters and recent problems. Message contents are never included."
      actions={<>
        <button type="button" onClick={() => void run("refresh")}>Run diagnostics</button>
        <button type="button" className="primary" onClick={async () => { const r = await run<string>("diagnostics_report"); if (r.ok) setReport(r.value); }}>Preview report…</button>
      </>}>
      <Card title="Backends">
        {snapshot.backends.map((b) => (
          <details key={b.id} className="rule">
            <summary>{b.name} <Badge state={b.state} /></summary>
            <p>{b.detail}{b.version ? ` Version ${b.version}.` : ""}</p>
            {b.capabilities && (
              <dl className="facts">
                {Object.entries(b.capabilities).map(([k, v]) => <div key={k} className="pair"><dt>{words(k)}</dt><dd>{typeof v === "boolean" ? (v ? "Yes" : "No") : v}</dd></div>)}
              </dl>
            )}
          </details>
        ))}
      </Card>
      <div className="grid two">
        <Card title="Counters">
          <dl className="facts">
            {Object.entries(snapshot.counters).map(([k, v]) => <div key={k} className="pair"><dt>{words(k)}</dt><dd>{v}</dd></div>)}
          </dl>
        </Card>
        <Card title="Performance">
          <dl className="facts">
            <div className="pair"><dt>latency samples</dt><dd>{latency.samples}</dd></div>
            <div className="pair"><dt>median</dt><dd>{formatUs(latency.medianUs)}</dd></div>
            <div className="pair"><dt>95th percentile</dt><dd>{formatUs(latency.p95Us)}</dd></div>
            <div className="pair"><dt>99th percentile</dt><dd>{formatUs(latency.p99Us)}</dd></div>
            <div className="pair"><dt>maximum</dt><dd>{formatUs(latency.maxUs)}</dd></div>
            <div className="pair"><dt>input queue high-water</dt><dd>{queues.ingressHighWater} / {queues.ingressCapacity}</dd></div>
            <div className="pair"><dt>output queue high-water</dt><dd>{queues.outputHighWater} / {queues.outputCapacity}</dd></div>
          </dl>
          <p className="muted">Latency is measured from receipt inside MIDI Hub to hand-off to the output driver. It excludes configured delays and driver or device time.</p>
        </Card>
      </div>
      <Card title="Where the time goes">
        <div className="scroll">
          <table aria-label="Time inside MIDI Hub">
            <thead><tr><th>Step</th><th>Typical</th><th>99% under</th><th>Longest</th></tr></thead>
            <tbody>
              {([["Waiting for the router", snapshot.stages.ingressWait], ["Routing one message", snapshot.stages.processing], ["Loop protection (sampled)", snapshot.stages.guard], ["Filters and mappings (sampled)", snapshot.stages.filterAndMapping]] as const).map(([label, t]) => (
                <tr key={label}><td>{label}</td><td>{t.samples ? formatUs(t.medianUs) : "—"}</td><td>{t.samples ? formatUs(t.p99Us) : "—"}</td><td>{t.samples ? formatUs(t.maxUs) : "—"}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
        <p role="status" aria-label="Congestion">
          {behind.length === 0 ? "No output is behind right now." : `Behind right now: ${behind.map((o) => o.name).join(", ")}.`}
        </p>
        <div className="scroll">
          <table aria-label="Outputs">
            <thead><tr><th>Output</th><th>Now</th><th>Queued</th><th>Waiting for</th><th>Sent</th><th>Slow (over 5 ms)</th><th>Dropped</th><th>Failed</th><th>Longest queue</th><th>Queue wait, 99% under</th><th>Driver, 99% under</th></tr></thead>
            <tbody>
              {snapshot.outputs.map((o) => (
                <tr key={o.endpoint}><td>{o.name}</td><td><Badge state={o.state} /></td><td>{o.queueLength} / {o.queueCapacity}</td><td>{o.oldestAgeUs ? formatUs(o.oldestAgeUs) : "—"}</td><td>{o.sends}</td><td>{o.slowSends}</td><td>{o.dropped}</td><td>{o.failed}</td><td>{o.queueHighWater}</td><td>{formatUs(o.wait.p99Us)}</td><td>{formatUs(o.send.p99Us)}</td></tr>
              ))}
              {snapshot.outputs.length === 0 && <tr><td colSpan={11} className="muted">No output is open.</td></tr>}
            </tbody>
          </table>
        </div>
        <p className="muted">A long queue wait with slow driver calls means that output, or the program reading it, is not keeping up. A long wait for the router with quick outputs means the PC is busy.</p>
      </Card>
      <Card title="Recent errors">
        {snapshot.errors.length === 0 ? <Empty title="No errors recorded" /> : (
          <div className="scroll">
            <table>
              <thead><tr><th>Time</th><th>Code</th><th>What happened</th><th>Next step</th><th>Count</th><th>ID</th></tr></thead>
              <tbody>
                {[...snapshot.errors].reverse().map((e) => (
                  <tr key={e.error.correlationId}>
                    <td>{new Date(e.timeMs).toLocaleTimeString()}</td>
                    <td><code>{e.error.code}</code></td>
                    <td>{e.error.message}<div className="muted">{e.error.cause}</div></td>
                    <td>{e.error.nextStep}</td>
                    <td>{e.count}</td>
                    <td>{e.error.correlationId}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>
      {report !== null && (
        <Dialog title="Diagnostic report" wide onClose={() => setReport(null)}>
          <p className="muted">Review the contents. Your Windows account name and profile path are replaced. Device and route names remain.</p>
          <textarea readOnly value={report} rows={18} aria-label="Report contents" />
          <div className="row end-actions">
            <button type="button" className="primary" onClick={() => void run("export_text", { kind: "diagnostics", content: report })}>Save…</button>
          </div>
        </Dialog>
      )}
    </Page>
  );
}
