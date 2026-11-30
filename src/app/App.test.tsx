import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App, PAGES } from "./App";
import type { Api } from "./api";
import { csvCell, formatList, parseHex, parseList } from "./midi";
import type { Endpoint, MonitorRow, Route, Snapshot } from "./types";
import { emptyRoute } from "./midi";
import { buildMessage } from "../components/MessageInput";
import { filterRows } from "../features/Monitor";
import { curveValue, movePoint } from "../features/Mapping";

const endpoint = (id: string, name: string, direction: Endpoint["direction"]): Endpoint => ({
  id, name, direction, backend: "winmm", kind: "system", ambiguous: false, open: false, muted: false,
  listening: false, messages: 0, lastActivityMs: null, error: null,
});
const keys = endpoint("winmm:in:1", "Keys", "source");
const synth = endpoint("winmm:out:1", "Synth", "destination");

const none = { samples: 0, medianUs: 0, p95Us: 0, p99Us: 0, maxUs: 0 };

function snapshot(routes: Route[] = [], patch: Partial<Snapshot> = {}): Snapshot {
  return {
    revision: 1, state: "ready", paused: false, uptimeMs: 1, endpoints: [keys, synth],
    routes: routes.map((r) => ({ id: r.id, state: "active", detail: "", cyclic: false, counters: { sent: 0, filtered: 0, overflow: 0, failed: 0 }, sourceCandidates: [], destinationCandidates: [] })),
    backends: [{ id: "winmm", name: "Legacy MIDI 1.0", state: "ready", detail: "d", version: null, capabilities: { midi1Io: true } }],
    counters: { messages_received_total: 0, messages_sent_total: 0 },
    latency: { samples: 0, medianUs: 0, p95Us: 0, p99Us: 0, maxUs: 0 }, routeLatency: {},
    stages: { ingressWait: none, processing: none, guard: none, filterAndMapping: none }, outputs: [],
    queues: { ingressCapacity: 10, ingressHighWater: 0, outputCapacity: 10, outputHighWater: 0 },
    errors: [], recorder: { recording: false, playing: false, events: 0, durationMs: 0, full: false },
    activeNotes: 0, virtualProvider: false, publishedPorts: [], loadWarning: null, staleDevices: [],
    config: {
      schemaVersion: 1, activeProfileId: "p", presets: [], backendPreferences: { selection: "automatic" },
      profiles: [{ id: "p", name: "Default", ports: [], routes, restore: "restore" }],
      settings: {
        theme: "dark", fontFamily: "segoeUi", cornerRadiusPx: 8, titleBar: "system", windowControls: "right", sidebarCollapsed: false,
        closeToTray: true, closeNoticeShown: false, startAtLogin: false, startMinimized: false, reduceMotion: "system",
        maxSysexBytes: 65536, rateLimitPerSec: 3000, hopLimit: 8, monitorEnabled: true, monitorHistory: 2000, monitorRatePerSec: 1000, portWarningThreshold: 16,
      },
    },
    ...patch,
  };
}

function mockApi(state: Snapshot, handlers: Record<string, (args?: Record<string, unknown>) => unknown> = {}) {
  const calls: [string, Record<string, unknown> | undefined][] = [];
  const api: Api = {
    call: async <T,>(command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      if (handlers[command]) return handlers[command](args) as T;
      if (command === "snapshot") return state as T;
      if (command === "diagnostics_report") return JSON.stringify({ windows: { name: "Windows 10", build: 19045 } }) as T;
      if (command === "monitor_fetch") return { rows: [], lastSeq: 0, sampledTotal: 0, enabled: true } as T;
      if (command === "preview") return { input: { bytes: [144, 60, 100], summary: "Note On" }, steps: [], outputs: [{ bytes: [144, 60, 100], summary: "Note On" }], blockedAt: null, blockedRule: null } as T;
      return undefined as T;
    },
    on: () => () => {},
  };
  return { api, calls, sent: (name: string) => calls.filter((c) => c[0] === name).map((c) => c[1]) };
}

const route = (): Route => ({ ...emptyRoute(keys, synth), id: "r1", name: "Keys to synth" });
const go = async (user: ReturnType<typeof userEvent.setup>, page: string) =>
  user.click(within(await screen.findByRole("navigation", { name: "Main" })).getByRole("button", { name: page }));

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("application shell", () => {
  it("renders every screen with a heading and current navigation state", async () => {
    const user = userEvent.setup();
    const { api } = mockApi(snapshot([route()]));
    render(<App api={api} />);
    for (const page of PAGES) {
      await go(user, page);
      expect(screen.getByRole("heading", { level: 1, name: page })).toBeTruthy();
      expect(screen.getByRole("button", { name: page, current: "page" })).toBeTruthy();
    }
    expect(screen.queryByText("This screen could not be displayed.")).toBeNull();
  });

  it("explains an unreachable engine instead of showing empty data", async () => {
    const api: Api = { call: () => Promise.reject({ code: "IPC_UNAVAILABLE", message: "No engine here.", nextStep: "Start MIDI Hub." }), on: () => () => {} };
    render(<App api={api} />);
    expect(await screen.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("No engine here."));
  });

  it("applies theme, radius and light-theme motion default", async () => {
    const s = snapshot();
    s.config.settings.theme = "light";
    render(<App api={mockApi(s).api} />);
    await screen.findByRole("navigation", { name: "Main" });
    // The appearance is applied in an effect, which can run after the first paint.
    await waitFor(() => expect(document.documentElement.style.getPropertyValue("--radius")).toBe("8px"));
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(document.documentElement.dataset.motion).toBe("off");
    expect(document.documentElement.style.getPropertyValue("--radius")).toBe("8px");
  });

  it("stops polling while the window is hidden", async () => {
    let visibility: (v: unknown) => void = () => {};
    const mock = mockApi(snapshot());
    mock.api.on = (event, handler) => {
      if (event === "window-visibility") visibility = handler;
      return () => {};
    };
    vi.useFakeTimers({ shouldAdvanceTime: true });
    render(<App api={mock.api} />);
    await screen.findByRole("navigation", { name: "Main" });
    act(() => visibility(false));
    const before = mock.sent("snapshot").length;
    await act(() => vi.advanceTimersByTimeAsync(5000));
    expect(mock.sent("snapshot").length).toBe(before);
    act(() => visibility(true));
    await waitFor(() => expect(mock.sent("snapshot").length).toBeGreaterThan(before));
  });

  it("opens the command palette ready for typing", async () => {
    const user = userEvent.setup();
    render(<App api={mockApi(snapshot()).api} />);
    await screen.findByRole("navigation", { name: "Main" });
    await user.keyboard("{Control>}k{/Control}");
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Search commands" }));
    await user.keyboard("diagnostics{Enter}");
    expect(screen.getByRole("heading", { level: 1, name: "Diagnostics" })).toBeTruthy();
  });

  it("suppresses the browser context menu except in text fields", async () => {
    const user = userEvent.setup();
    render(<App api={mockApi(snapshot()).api} />);
    await screen.findByRole("navigation", { name: "Main" });
    // fireEvent returns false when the default action was prevented.
    expect(fireEvent.contextMenu(screen.getByRole("heading", { level: 1 }))).toBe(false);
    await user.keyboard("{Control>}k{/Control}");
    expect(fireEvent.contextMenu(screen.getByRole("textbox", { name: "Search commands" }))).toBe(true);
  });

  it("panic is reachable from every screen", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot());
    render(<App api={mock.api} />);
    await go(user, "Profiles");
    await user.click(screen.getByRole("button", { name: "Panic" }));
    expect(mock.sent("panic_stop")).toEqual([{ route: null }]);
  });
});

const pc = endpoint("winmm:out:9", "Microsoft GS Wavetable Synth", "destination");
const withPc = (patch: Partial<Route> = {}) =>
  snapshot([route(), { ...emptyRoute(keys, pc), id: "r2", name: "Keys to PC", ...patch }], { endpoints: [keys, synth, pc] });

describe("PC sound", () => {
  it("switches every route into the Windows synth with one control", async () => {
    const user = userEvent.setup();
    const mock = mockApi(withPc());
    render(<App api={mock.api} />);
    const sound = await screen.findByRole("switch", { name: "PC sound" });
    expect(sound.getAttribute("aria-checked")).toBe("true");
    await user.click(sound);
    expect(mock.sent("set_pc_sound")).toEqual([{ on: false }]);
  });

  it("shows off when the only such route is disabled", async () => {
    render(<App api={mockApi(withPc({ enabled: false })).api} />);
    expect((await screen.findByRole("switch", { name: "PC sound" })).getAttribute("aria-checked")).toBe("false");
  });

  it("shows off when those routes are muted", async () => {
    render(<App api={mockApi(withPc({ muted: true })).api} />);
    expect((await screen.findByRole("switch", { name: "PC sound" })).getAttribute("aria-checked")).toBe("false");
  });

  it("offers to set it up, creating nothing without Save", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot([route()], { endpoints: [keys, synth, pc] }));
    render(<App api={mock.api} />);
    await user.click(await screen.findByRole("button", { name: "Set up PC sound" }));
    expect((screen.getByLabelText(/^Destination/) as HTMLSelectElement).value).toBe(pc.id);
    expect((screen.getByLabelText(/^Source/) as HTMLSelectElement).value).toBe(keys.id);
    expect(mock.sent("save_route")).toHaveLength(0);
  });
});

describe("dashboard", () => {
  it("cables each source to its destinations and mutes from there", async () => {
    const user = userEvent.setup();
    const mock = mockApi(withPc());
    render(<App api={mock.api} />);
    const bay = await screen.findByRole("list", { name: "Routes from Keys" });
    expect(within(bay).getAllByRole("listitem")).toHaveLength(2);
    await user.click(within(bay).getByRole("button", { name: "Mute Synth" }));
    expect(mock.sent("set_route_muted")).toEqual([{ id: "r1", muted: true }]);
  });

  it("lights the keys being played and stops asking when the screen is left", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot([route()]), {
      note_activity: () => [{ source: keys.id, held: [60], struck: [64], lastNote: 64, velocity: 83, count: 2 }],
    });
    render(<App api={mock.api} />);
    const board = await screen.findByRole("img", { name: /keyboard/i });
    await waitFor(() => expect(board.querySelector('[data-note="60"]')?.getAttribute("data-on")).toBe("true"));
    expect(board.querySelector('[data-note="64"]')?.getAttribute("data-on")).toBe("true");
    expect(board.querySelector('[data-note="62"]')?.getAttribute("data-on")).toBe("false");
    expect(screen.getByTestId("last-note").textContent).toBe("E4");
    await go(user, "Settings");
    const asked = mock.sent("note_activity").length;
    await new Promise((r) => setTimeout(r, 700));
    expect(mock.sent("note_activity").length).toBe(asked);
  });
});

describe("MIDI file export", () => {
  const recorded = () => snapshot([], { recorder: { recording: false, playing: false, events: 3, durationMs: 10, full: false } });

  it("exports the chosen file type and says what was left out", async () => {
    const user = userEvent.setup();
    const mock = mockApi(recorded(), { export_midi: () => ({ events: 2, tracks: 2, omittedRealTime: 5, closedNotes: 1 }) });
    render(<App api={mock.api} />);
    await go(user, "Processing");
    await user.selectOptions(screen.getByLabelText(/^MIDI file type/), "multi");
    await user.click(screen.getByRole("button", { name: "Export MIDI file…" }));
    expect(mock.sent("export_midi")).toEqual([{ kind: "multi" }]);
    const note = await screen.findByText(/MIDI file saved/);
    for (const text of ["2 messages", "5 clock or other real-time messages left out", "1 held note ended"]) expect(note.textContent).toContain(text);
    expect(mock.sent("recording_save")).toHaveLength(0);
  });

  it("is unavailable with nothing recorded and quiet when cancelled", async () => {
    const user = userEvent.setup();
    render(<App api={mockApi(snapshot()).api} />);
    await go(user, "Processing");
    expect(screen.getByRole("button", { name: "Export MIDI file…" })).toHaveProperty("disabled", true);
    cleanup();
    render(<App api={mockApi(recorded(), { export_midi: () => null }).api} />);
    await go(user, "Processing");
    await user.click(screen.getByRole("button", { name: "Export MIDI file…" }));
    expect(screen.queryByText(/MIDI file saved/)).toBeNull();
  });
});

describe("diagnostics", () => {
  it("names the congested output and where the time goes", async () => {
    const user = userEvent.setup();
    const slow = { ...none, samples: 40, medianUs: 20000, p99Us: 800000, maxUs: 900000 };
    render(<App api={mockApi(snapshot([route()], {
      stages: { ingressWait: { ...none, samples: 9, medianUs: 12, p99Us: 90 }, processing: none, guard: none, filterAndMapping: none },
      outputs: [{ endpoint: synth.id, name: "Synth", sends: 40, slowSends: 31, dropped: 2, queueHighWater: 37, wait: slow, send: slow, failed: 3, queueLength: 612, queueCapacity: 2048, oldestAgeUs: 1_500_000, state: "critical" }],
    })).api} />);
    expect((await screen.findByText(/Synth is falling behind/)).textContent).toContain("612");
    await go(user, "Diagnostics");
    const outputs = screen.getByRole("table", { name: "Outputs" });
    const row = within(outputs).getByRole("row", { name: /Synth/ });
    for (const text of ["Critical", "612 / 2048", "1500.00 ms", "40", "31", "2", "3", "37", "800.00 ms"]) expect(row.textContent).toContain(text);
    expect(screen.getByRole("status", { name: "Congestion" }).textContent).toContain("Synth");
    expect(screen.getByRole("table", { name: "Time inside MIDI Hub" }).textContent).toContain("Waiting for the router");
  });
});

describe("appearance and about", () => {
  it("previews corner rounding while dragging and saves once on release", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot());
    render(<App api={mock.api} />);
    await go(user, "Settings");
    const slider = screen.getByRole("slider", { name: /Corner rounding/ });
    for (const v of ["12", "16", "20"]) fireEvent.change(slider, { target: { value: v } });
    expect(mock.sent("save_settings")).toHaveLength(0);
    expect((slider as HTMLInputElement).value).toBe("20");
    expect(document.documentElement.style.getPropertyValue("--radius-preview")).toBe("20px");
    fireEvent.pointerUp(slider);
    await waitFor(() => expect(mock.sent("save_settings")).toHaveLength(1));
    expect((mock.sent("save_settings")[0]!.settings as { cornerRadiusPx: number }).cornerRadiusPx).toBe(20);
  });

  it("shows the version and its update log", async () => {
    const user = userEvent.setup();
    render(<App api={mockApi(snapshot()).api} />);
    await user.click(await screen.findByRole("button", { name: "Update log v1.0.0" }));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getAllByRole("heading", { name: /^1.0.0/ }).length).toBeGreaterThan(0);
    expect(within(dialog).getAllByRole("listitem").length).toBeGreaterThan(3);
  });
});

describe("stale device list", () => {
  it("explains it and restarts only when asked", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot([], { staleDevices: ["loopMIDI Port"] }));
    render(<App api={mock.api} />);
    expect((await screen.findByRole("alert")).textContent).toContain("loopMIDI Port");
    expect(mock.sent("restart")).toHaveLength(0);
    await user.click(screen.getByRole("button", { name: "Restart MIDI Hub" }));
    expect(mock.sent("restart")).toHaveLength(1);
  });
});

describe("routing", () => {
  it("creates a route only on save", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot());
    render(<App api={mock.api} />);
    await go(user, "Routing");
    await user.click(screen.getByRole("button", { name: "New route" }));
    const save = screen.getByRole("button", { name: "Save route" });
    expect(save).toHaveProperty("disabled", true);
    await user.selectOptions(screen.getByLabelText(/^Source/), keys.id);
    await user.selectOptions(screen.getByLabelText(/^Destination/), synth.id);
    expect(mock.sent("save_route")).toHaveLength(0);
    await user.click(save);
    const sent = mock.sent("save_route")[0]!.route as Route;
    expect([sent.name, sent.source.id, sent.destination.id, sent.allowCycle]).toEqual(["Keys → Synth", keys.id, synth.id, false]);
  });

  it("asks before enabling a loop and only then acknowledges it", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot(), {
      save_route: (args) => {
        if (!(args!.route as Route).allowCycle) throw { code: "ROUTE_CYCLE_WARNING", message: "Loop: A → A", nextStep: "" };
        return args!.route;
      },
    });
    render(<App api={mock.api} />);
    await go(user, "Routing");
    await user.click(screen.getByRole("button", { name: "New route" }));
    await user.selectOptions(screen.getByLabelText(/^Source/), keys.id);
    await user.selectOptions(screen.getByLabelText(/^Destination/), synth.id);
    await user.click(screen.getByRole("button", { name: "Save route" }));
    expect(mock.sent("save_route")).toHaveLength(1);
    await user.click(await screen.findByRole("button", { name: "Enable the loop anyway" }));
    expect((mock.sent("save_route")[1]!.route as Route).allowCycle).toBe(true);
  });

  it("confirms deletion and offers undo", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot([route()]));
    render(<App api={mock.api} />);
    await go(user, "Routing");
    await user.click(screen.getByRole("button", { name: "Delete" }));
    expect(mock.sent("delete_route")).toHaveLength(0);
    const dialog = screen.getByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    expect(mock.sent("delete_route")).toEqual([{ id: "r1" }]);
    await user.click(await screen.findByRole("button", { name: "Undo" }));
    expect((mock.sent("save_route")[0]!.route as Route).id).toBe("r1");
  });

  it("shows an engine error with its next step", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot([route()]), { set_route_muted: () => { throw { code: "X", message: "It failed.", nextStep: "Do this." }; } });
    render(<App api={mock.api} />);
    await go(user, "Routing");
    await user.click(screen.getByRole("button", { name: "Mute" }));
    expect((await screen.findByRole("alert")).textContent).toContain("Do this.");
  });
});

describe("honest capability states", () => {
  it("offers no port creation without a provider", async () => {
    const user = userEvent.setup();
    render(<App api={mockApi(snapshot()).api} />);
    await go(user, "Virtual Ports");
    expect(screen.queryByRole("button", { name: "Create port" })).toBeNull();
    expect(screen.getByText("This build cannot create virtual ports")).toBeTruthy();
    await go(user, "Settings");
    expect(screen.queryByRole("option", { name: /Third-party/ })).toBeNull();
    expect(screen.queryByRole("option", { name: "Windows MIDI Services" })).toBeNull();
  });

  it("creates a port through the engine when a provider exists", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot([], { virtualProvider: true }));
    render(<App api={mock.api} />);
    await go(user, "Virtual Ports");
    await user.click(screen.getByRole("button", { name: "Create port" }));
    await user.type(screen.getByLabelText(/^Name/), "Hub A");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(mock.sent("create_port")[0]!.port).toMatchObject({ name: "Hub A", persistent: true });
  });
});

describe("editing", () => {
  it("previews without sending and saves mapping changes on request", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot([route()]));
    render(<App api={mock.api} />);
    await go(user, "Mapping");
    await user.click(screen.getByRole("button", { name: "Add rule" }));
    await waitFor(() => expect(mock.sent("preview").length).toBeGreaterThan(1));
    expect(mock.sent("send_test")).toHaveLength(0);
    expect(mock.sent("save_route")).toHaveLength(0);
    await user.click(screen.getByRole("button", { name: "Save route" }));
    expect((mock.sent("save_route")[0]!.route as Route).mappings).toHaveLength(1);
  });

  it("requires confirmation before a test send", async () => {
    const user = userEvent.setup();
    const mock = mockApi(snapshot());
    render(<App api={mock.api} />);
    await go(user, "Processing");
    await user.selectOptions(screen.getByLabelText("Destination"), synth.id);
    await user.click(screen.getByRole("button", { name: "Send test…" }));
    expect(mock.sent("send_test")).toHaveLength(0);
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(mock.sent("send_test")).toEqual([{ endpoint: synth.id, bytes: [0x90, 60, 100] }]);
  });
});

describe("helpers", () => {
  it("parses and formats lists and hex", () => {
    expect(parseList("1, 5-7, 5", 1, 16)).toEqual([1, 5, 6, 7]);
    expect(parseList("0", 1, 16)).toBeNull();
    expect(parseList("9-3", 0, 127)).toBeNull();
    expect(formatList([1, 5, 6, 7, 9, 10])).toBe("1, 5-7, 9, 10");
    expect(parseHex("90 3c 64")).toEqual([144, 60, 100]);
    expect(parseHex("90 xyz")).toBeNull();
  });
  it("builds messages including 14-bit pitch bend", () => {
    expect(buildMessage("bend", 2, 8192, 0, "")).toEqual([0xe1, 0, 0x40]);
    expect(buildMessage("program", 16, 5, 99, "")).toEqual([0xcf, 5]);
  });
  it("neutralises spreadsheet formulas in CSV", () => {
    expect(csvCell('=1+1 "x"')).toBe('"\'=1+1 ""x"""');
  });
  it("keeps curves monotonic and matching the engine at the ends", () => {
    expect(movePoint([[0, 0], [64, 64], [127, 127]], 1, 500)[1]).toEqual([64, 127]);
    for (const type of ["linear", "soft", "hard", "exponential", "logarithmic"] as const) {
      expect([curveValue({ type }, 0), curveValue({ type }, 127)]).toEqual([0, 127]);
    }
  });
  it("filters monitor rows", () => {
    const row = (patch: Partial<MonitorRow>): MonitorRow => ({ seq: 1, timeMs: 0, kind: "ingress", endpoint: "a", route: null, channel: 1, messageClass: "noteOn", summary: "Note On C4", bytes: [144, 60, 1], length: 3, status: "received", ...patch });
    const rows = [row({}), row({ seq: 2, kind: "egress", channel: 2 })];
    const none = { kind: "", endpoint: "", channel: "", type: "", search: "" };
    expect(filterRows(rows, none)).toHaveLength(2);
    expect(filterRows(rows, { ...none, channel: "2" })).toHaveLength(1);
    expect(filterRows(rows, { ...none, search: "90 3c" })).toHaveLength(2);
    expect(filterRows(rows, { ...none, kind: "error" })).toHaveLength(0);
  });
});
