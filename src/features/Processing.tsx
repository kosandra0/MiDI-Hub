import { useState } from "react";
import { useApp } from "../app/context";
import { hex } from "../app/midi";
import type { SmfSummary } from "../app/types";
import { DEFAULT_MESSAGE, MessageInput } from "../components/MessageInput";
import { Card, Check, Field, Page } from "../components/ui";

export function Processing() {
  const { snapshot, run, notify, confirm } = useApp();
  const outputs = snapshot.endpoints.filter((e) => e.direction === "destination" && e.kind !== "internal");
  const [sysex, setSysex] = useState(false);
  const [fileType, setFileType] = useState<"single" | "multi">("single");
  const [target, setTarget] = useState("");
  const [speed, setSpeed] = useState(1);
  const [repeat, setRepeat] = useState(false);
  const [testTarget, setTestTarget] = useState("");
  const [bytes, setBytes] = useState<number[] | null>(DEFAULT_MESSAGE);
  const rec = snapshot.recorder;
  const outputSelect = (value: string, set: (v: string) => void) => (
    <select value={value} onChange={(e) => set(e.target.value)}>
      <option value="">Choose an output…</option>
      {outputs.map((o) => <option key={o.id} value={o.id}>{o.name}</option>)}
    </select>
  );

  async function exportMidi() {
    const r = await run<SmfSummary | null>("export_midi", { kind: fileType });
    if (!r.ok || !r.value) return;
    const { events, omittedRealTime, closedNotes } = r.value;
    const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
    notify([
      `MIDI file saved with ${count(events, "message", "messages")}.`,
      omittedRealTime ? `${count(omittedRealTime, "clock or other real-time message", "clock or other real-time messages")} left out.` : "",
      closedNotes ? `${count(closedNotes, "held note", "held notes")} ended at the end of the file.` : "",
    ].filter(Boolean).join(" "));
  }

  async function sendTest() {
    const output = outputs.find((o) => o.id === testTarget);
    if (!output || !bytes) return;
    if (!(await confirm({ title: "Send test message?", body: `${hex(bytes)} will be sent to “${output.name}”. It may make sound or change settings on the device.`, action: "Send" }))) return;
    if ((await run("send_test", { endpoint: testTarget, bytes })).ok) notify("Test message sent.");
  }

  return (
    <Page title="Processing" description="Emergency stop, recording, playback and test messages.">
      <Card title="Emergency">
        <p className="muted">Panic releases held notes and sends sustain off, All Notes Off and All Sound Off to open outputs. System Reset is never sent. {snapshot.activeNotes} note(s) currently tracked.</p>
        <div className="row wrap">
          <button type="button" className="danger" onClick={() => void run("panic_stop", { route: null })}>Panic</button>
          <button type="button" onClick={() => void run("set_paused", { paused: !snapshot.paused })}>{snapshot.paused ? "Resume routing" : "Pause routing"}</button>
        </div>
      </Card>
      <Card title="Recorder">
        <p className="muted">Off until you start it. Records received messages, kept locally. {rec.recording ? "Recording… " : ""}{rec.events} events, {(rec.durationMs / 1000).toFixed(1)} s.{rec.full ? " The recording reached its size limit." : ""}</p>
        <div className="row wrap">
          {rec.recording
            ? <button type="button" className="primary" onClick={() => void run("record_stop")}>Stop recording</button>
            : <button type="button" className="primary" disabled={rec.playing} onClick={async () => {
                if (rec.events && !(await confirm({ title: "Replace recording?", body: "The unsaved recording in memory is discarded.", action: "Record" }))) return;
                void run("record_start", { includeSysex: sysex });
              }}>Start recording</button>}
          <Check label="Include SysEx data" checked={sysex} disabled={rec.recording} onChange={setSysex} />
          <button type="button" disabled={!rec.events || rec.recording} onClick={() => void run<boolean>("recording_save").then((r) => r.ok && r.value && notify("Recording saved."))}>Save…</button>
          <button type="button" disabled={rec.recording} onClick={() => void run<number | null>("recording_load").then((r) => r.ok && r.value !== null && notify(`Loaded ${r.value} events.`))}>Load…</button>
        </div>
        <div className="row wrap end">
          <Field label="MIDI file type" hint="Written at 120 BPM; timing is kept, tempo and bars are not recorded.">
            <select value={fileType} onChange={(e) => setFileType(e.target.value as "single" | "multi")}>
              <option value="single">Type 0, one track</option>
              <option value="multi">Type 1, one track per input</option>
            </select>
          </Field>
          <button type="button" disabled={!rec.events || rec.recording} onClick={() => void exportMidi()}>Export MIDI file…</button>
        </div>
        <div className="row wrap end">
          <Field label="Play to">{outputSelect(target, setTarget)}</Field>
          <Field label="Speed">
            <select value={speed} onChange={(e) => setSpeed(Number(e.target.value))}>{[0.25, 0.5, 1, 1.5, 2, 4].map((s) => <option key={s} value={s}>{s}×</option>)}</select>
          </Field>
          <Check label="Loop" checked={repeat} onChange={setRepeat} />
          {rec.playing
            ? <button type="button" className="danger" onClick={() => void run("stop_playback")}>Stop playback</button>
            : <button type="button" disabled={!target || !rec.events || rec.recording} onClick={() => void run("play", { destination: target, speed, repeat })}>Play</button>}
        </div>
      </Card>
      <Card title="Send a test message">
        <div className="row wrap end">
          <Field label="Destination">{outputSelect(testTarget, setTestTarget)}</Field>
        </div>
        <MessageInput onChange={setBytes} />
        <button type="button" disabled={!testTarget || !bytes} onClick={() => void sendTest()}>Send test…</button>
        <p className="muted">A test Note On is followed by its Note Off after 0.4 seconds.</p>
      </Card>
    </Page>
  );
}
