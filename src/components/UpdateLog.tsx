import changelog from "../../CHANGELOG.md?raw";
import { Dialog } from "./ui";

interface Release { title: string; notes: string[] }

/** The headings and bullet points of CHANGELOG.md, built into the app. */
export function parseChangelog(text: string): Release[] {
  const releases: Release[] = [];
  for (const line of text.split(/\r?\n/)) {
    const current = releases[releases.length - 1];
    if (line.startsWith("## ")) releases.push({ title: line.slice(3).trim(), notes: [] });
    else if (current && line.startsWith("- ")) current.notes.push(line.slice(2).trim());
    else if (current?.notes.length && /^\s+\S/.test(line)) current.notes[current.notes.length - 1] += ` ${line.trim()}`;
  }
  return releases;
}

export function UpdateLog({ version, onClose }: { version: string; onClose: () => void }) {
  return (
    <Dialog title="Update log" onClose={onClose}>
      <p className="muted">You are using MIDI Hub {version}.</p>
      <div className="releases">
        {parseChangelog(changelog).map((r) => (
          <section key={r.title}>
            <h3>{r.title}</h3>
            <ul>{r.notes.map((n) => <li key={n}>{n.replace(/`/g, "")}</li>)}</ul>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
