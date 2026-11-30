// Converts the specification's generated matrices (Appendices A, O, P) into
// JSON fixtures read by the Rust conformance tests.
// Usage: node scripts/extract-fixtures.mjs <path-to-IMPLEMENTATION.md>
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";

const source = process.argv[2] ?? "MIDI_Hub_Implementation Plan/IMPLEMENTATION.md";
const blocks = readFileSync(source, "utf8").split(/^#### /m).slice(1);
const num = (text, re) => {
  const m = text.match(re);
  if (!m) throw new Error(`pattern ${re} not found in: ${text.slice(0, 120)}`);
  return m.slice(1).map(Number);
};
const out = { note: [], cc: [], pitchBend: [], mapMatrix: [], ccMatrix: [], route: [], feedback: [] };
const NOTE = /Note On(?:,| on)(?: MIDI)? channel (\d+), note (\d+), velocity (\d+)/;
const CC = /Control Change(?: on)?,? channel (\d+), controller (\d+), value (\d+)/;

for (const b of blocks) {
  const id = b.split(/\s/)[0];
  const input = b.match(/\*\*Input(?: condition)?:\*\*([^\n]*)/)?.[1] ?? "";
  const expected = b.match(/\*\*Expected(?: output)?:\*\*([^\n]*)/)?.[1] ?? "";
  if (id.startsWith("MIDI-NOTE-")) {
    out.note.push({ id, input: num(input, NOTE), expected: num(expected, NOTE) });
  } else if (id.startsWith("MIDI-CC-")) {
    const [channel, controller, value] = num(input, CC);
    const [result] = num(expected, /value (\d+)/);
    out.cc.push({ id, input: [channel, controller, value], expected: [channel, controller, result] });
  } else if (id.startsWith("MIDI-PB-")) {
    const [value] = num(input, /14-bit value (\d+)/);
    const channel = parseInt(input.match(/status `0xE([0-9A-F])`/)[1], 16) + 1;
    const [result] = num(expected, /pitch bend value (\d+)/);
    out.pitchBend.push({ id, channel, input: value, expected: result });
  } else if (id.startsWith("MAP-MATRIX-")) {
    const rule = b.match(/\*\*Rule:\*\* `([^`]+)`/)[1];
    out.mapMatrix.push({ id, rule, input: num(input, NOTE), expected: num(expected, NOTE) });
  } else if (id.startsWith("CC-MATRIX-")) {
    const rule = b.match(/\*\*Rule:\*\* `([^`]+)`/)[1];
    out.ccMatrix.push({ id, rule, input: num(input, CC), expected: num(expected, CC) });
  } else if (id.startsWith("ROUTE-")) {
    const [sources, destinations] = num(b, /with (\d+) source\(s\) and (\d+) destination/);
    out.route.push({ id, topology: /Merge topology/.test(b) ? "merge" : "fanout", sources, destinations });
  } else if (id.startsWith("FEEDBACK-")) {
    const [hopLimit, rate] = num(b, /Hop limit (\d+), observed rate (\d+)/);
    out.feedback.push({ id, hopLimit, rate });
  }
}
mkdirSync("tests/midi-vectors", { recursive: true });
writeFileSync("tests/midi-vectors/spec-vectors.json", JSON.stringify(out) + "\n");
console.log(Object.fromEntries(Object.entries(out).map(([k, v]) => [k, v.length])));
