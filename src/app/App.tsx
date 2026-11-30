import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Dashboard } from "../features/Dashboard";
import { Diagnostics } from "../features/Diagnostics";
import { Filters } from "../features/Filters";
import { Mapping } from "../features/Mapping";
import { Monitor } from "../features/Monitor";
import { Processing } from "../features/Processing";
import { Profiles } from "../features/Profiles";
import { Routing } from "../features/Routing";
import { Settings } from "../features/Settings";
import { VirtualPorts } from "../features/VirtualPorts";
import { Badge, Dialog, ErrorBoundary } from "../components/ui";
import { Icon } from "../components/icons";
import { UpdateLog } from "../components/UpdateLog";
import logo from "../assets/logo.png";
import { version } from "../../package.json";
import { asError, type Api } from "./api";
import { Context, type AppContext, type Toast } from "./context";
import type { MidiError, Settings as Values, Snapshot } from "./types";

export const PAGES = ["Dashboard", "Virtual Ports", "Routing", "Mapping", "Filters", "Monitor", "Processing", "Profiles", "Diagnostics", "Settings"] as const;
type PageName = (typeof PAGES)[number];
const FONTS: Record<Values["fontFamily"], string> = {
  segoeUi: '"Segoe UI", system-ui, sans-serif', calibri: "Calibri, system-ui, sans-serif", verdana: "Verdana, system-ui, sans-serif",
  georgia: "Georgia, serif", consolas: "Consolas, monospace",
};
const POLL_MS = 1000;

function useMedia(query: string): boolean {
  const [matches, setMatches] = useState(() => window.matchMedia(query).matches);
  useEffect(() => {
    const media = window.matchMedia(query);
    const change = () => setMatches(media.matches);
    media.addEventListener("change", change);
    return () => media.removeEventListener("change", change);
  }, [query]);
  return matches;
}

/** Apply theme, font, radius and motion preferences to the document. */
function useAppearance(s: Values | undefined) {
  const prefersDark = useMedia("(prefers-color-scheme: dark)");
  const prefersLess = useMedia("(prefers-reduced-motion: reduce)");
  useEffect(() => {
    const root = document.documentElement;
    const theme = !s || s.theme === "system" ? (prefersDark ? "dark" : "light") : s.theme;
    root.dataset.theme = theme;
    // Light theme keeps page transitions off unless explicitly enabled.
    const motion = s?.reduceMotion === "full" ? true : s?.reduceMotion === "reduced" ? false : !prefersLess && theme === "dark";
    root.dataset.motion = motion ? "on" : "off";
    root.style.setProperty("--radius", `${s?.cornerRadiusPx ?? 10}px`);
    root.style.setProperty("--font", FONTS[s?.fontFamily ?? "segoeUi"]);
  }, [s, prefersDark, prefersLess]);
}

function TitleBar({ settings, state }: { settings: Values; state: string }) {
  const controls = (
    <div className="window-controls">
      <button type="button" aria-label="Minimise" onClick={() => void getCurrentWindow().minimize()}>—</button>
      <button type="button" aria-label="Maximise or restore" onClick={() => void getCurrentWindow().toggleMaximize()}>▢</button>
      <button type="button" aria-label="Close" className="close" onClick={() => void getCurrentWindow().close()}>✕</button>
    </div>
  );
  return (
    <header className={`titlebar ${settings.titleBar} controls-${settings.windowControls}`} data-tauri-drag-region>
      {settings.windowControls === "left" && controls}
      <span className="title" data-tauri-drag-region>MIDI Hub</span>
      <span className="status" data-tauri-drag-region><Badge state={state} /></span>
      {settings.windowControls === "right" && controls}
    </header>
  );
}

function Palette({ commands, onClose }: { commands: [string, () => void][]; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const matches = commands.filter(([label]) => label.toLowerCase().includes(query.toLowerCase()));
  const pick = (action: () => void) => { onClose(); action(); };
  return (
    <Dialog title="Command palette" onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); if (matches[0]) pick(matches[0][1]); }}>
        <input data-autofocus aria-label="Search commands" placeholder="Type a command, then Enter" value={query} onChange={(e) => setQuery(e.target.value)} />
        <ul className="palette">
          {matches.map(([label, action]) => <li key={label}><button type="button" onClick={() => pick(action)}>{label}</button></li>)}
        </ul>
      </form>
    </Dialog>
  );
}

export function App({ api }: { api: Api }) {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [unreachable, setUnreachable] = useState<MidiError | null>(null);
  const [page, setPage] = useState<PageName>("Dashboard");
  const [hidden, setHidden] = useState(false);
  const [documentVisible, setDocumentVisible] = useState(true);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [question, setQuestion] = useState<{ title: string; body: string; action: string; answer: (v: boolean) => void } | null>(null);
  const [palette, setPalette] = useState(false);
  const [updates, setUpdates] = useState(false);
  const latest = useRef(0);
  const visible = !hidden && documentVisible;

  /** Responses that arrive out of order are discarded. */
  const load = useCallback(async () => {
    const mine = ++latest.current;
    try {
      const next = await api.call<Snapshot>("snapshot");
      if (mine === latest.current) {
        setSnapshot(next);
        setUnreachable(null);
      }
    } catch (e) {
      if (mine === latest.current) setUnreachable(asError(e));
    }
  }, [api]);

  useEffect(() => {
    if (!visible) return;
    void load();
    const timer = setInterval(load, POLL_MS);
    const off = api.on("engine-changed", () => void load());
    return () => {
      clearInterval(timer);
      off();
    };
  }, [api, load, visible]);

  useEffect(() => {
    const off = api.on("window-visibility", (v) => setHidden(v === false));
    const change = () => setDocumentVisible(document.visibilityState !== "hidden");
    document.addEventListener("visibilitychange", change);
    return () => {
      off();
      document.removeEventListener("visibilitychange", change);
    };
  }, [api]);

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPalette(true);
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);

  // The web view's own menu (Back, Refresh, Print) would reload away unsaved edits.
  // Text fields keep it for cut, copy and paste.
  useEffect(() => {
    const menu = (e: MouseEvent) => {
      if (!(e.target instanceof Element && e.target.closest("input:not([type=checkbox]):not([type=radio]), textarea"))) e.preventDefault();
    };
    window.addEventListener("contextmenu", menu);
    return () => window.removeEventListener("contextmenu", menu);
  }, []);

  const dismiss = useCallback((key: string) => setToasts((t) => t.filter((x) => x.key !== key)), []);
  const push = useCallback((toast: Omit<Toast, "count">) => {
    // Identical messages are grouped instead of stacking up.
    setToasts((list) => {
      const old = list.find((t) => t.key === toast.key);
      return [...list.filter((t) => t.key !== toast.key), { ...toast, count: (old?.count ?? 0) + 1 }].slice(-4);
    });
    if (!toast.error) setTimeout(() => dismiss(toast.key), toast.undo ? 10000 : 4000);
  }, [dismiss]);

  const actions = useMemo(() => {
    const report = (e: MidiError) => push({ key: e.code + e.message, text: e.message, detail: e.nextStep, error: true });
    const run: AppContext["run"] = async <T,>(command: string, args?: Record<string, unknown>) => {
      try {
        const value = await api.call<T>(command, args);
        await load();
        return { ok: true as const, value };
      } catch (e) {
        const error = asError(e);
        // A loop warning is answered by a question, not an error message.
        if (error.code !== "ROUTE_CYCLE_WARNING") report(error);
        await load();
        return { ok: false as const, error };
      }
    };
    return {
      run,
      report,
      notify: (text: string, undo?: () => void) => push({ key: text, text, error: false, undo }),
      confirm: (q: { title: string; body: string; action: string }) => new Promise<boolean>((answer) => setQuestion({ ...q, answer })),
    };
  }, [api, load, push]);

  useAppearance(snapshot?.config.settings);

  if (!snapshot) {
    return (
      <main className="boot">
        {unreachable ? (
          <div className="empty" role="alert">
            <strong>{unreachable.message}</strong>
            <div className="muted">{unreachable.nextStep}</div>
            <button type="button" onClick={() => void load()}>Try again</button>
          </div>
        ) : (
          <div className="skeleton" role="status">Starting the MIDI engine…</div>
        )}
      </main>
    );
  }

  const settings = snapshot.config.settings;
  const context: AppContext = { api, snapshot, visible, ...actions };
  const state = unreachable ? "faulted" : snapshot.paused ? "paused" : snapshot.state;
  const profile = snapshot.config.profiles.find((p) => p.id === snapshot.config.activeProfileId);
  const screen = {
    Dashboard: <Dashboard go={(p) => setPage(p as PageName)} />,
    "Virtual Ports": <VirtualPorts />,
    Routing: <Routing />,
    Mapping: <Mapping />,
    Filters: <Filters />,
    Monitor: <Monitor />,
    Processing: <Processing />,
    Profiles: <Profiles />,
    Diagnostics: <Diagnostics />,
    Settings: <Settings />,
  }[page];
  const answer = (v: boolean) => { question?.answer(v); setQuestion(null); };

  return (
    <Context.Provider value={context}>
      <div className="shell">
        {settings.titleBar !== "system" && <TitleBar settings={settings} state={state} />}
        <div className={settings.sidebarCollapsed ? "body collapsed" : "body"}>
          <nav aria-label="Main">
            <div className="brand">
              <img src={logo} alt="" width={30} height={30} />
              {!settings.sidebarCollapsed && <span><strong>MIDI Hub</strong><small className="muted">Version {version}</small></span>}
            </div>
            {PAGES.map((p) => (
              <button key={p} type="button" className={p === page ? "nav on" : "nav"} aria-current={p === page ? "page" : undefined} aria-label={p} title={p} onClick={() => setPage(p)}>
                <Icon name={p} />
                {!settings.sidebarCollapsed && <span>{p}</span>}
              </button>
            ))}
            <div className="spacer" />
            <button type="button" className="nav" aria-label={`Update log v${version}`} title={`Update log v${version}`} onClick={() => setUpdates(true)}>
              <Icon name="Updates" />
              {!settings.sidebarCollapsed && <span>Update log v{version}</span>}
            </button>
            <button type="button" className="nav" aria-label={settings.sidebarCollapsed ? "Expand sidebar" : "Collapse sidebar"}
              onClick={() => void actions.run("save_settings", { settings: { ...settings, sidebarCollapsed: !settings.sidebarCollapsed } })}>
              <Icon name={settings.sidebarCollapsed ? "Expand" : "Collapse"} />
              {!settings.sidebarCollapsed && <span>Collapse</span>}
            </button>
          </nav>
          <main key={page}>
            {snapshot.staleDevices.length > 0 && (
              <div className="notice stale" role="alert">
                <span>
                  <strong>Restart needed.</strong> Windows has not updated MIDI Hub&rsquo;s device list for{" "}
                  {snapshot.staleDevices.join(", ")}. Routing on other devices continues until you restart.
                </span>
                <button type="button" className="primary" onClick={() => void actions.run("restart")}>Restart MIDI Hub</button>
              </div>
            )}
            <ErrorBoundary>{screen}</ErrorBoundary>
          </main>
        </div>
        <footer className="statusbar">
          <Badge state={state} />
          <span>{profile?.name}</span>
          <span>{snapshot.routes.filter((r) => r.state === "active").length} active routes</span>
          <span>{snapshot.errors.length ? `${snapshot.errors.length} issue(s)` : "No issues"}</span>
          <span className="spacer" />
          <button type="button" className="ghost" onClick={() => setPalette(true)}>Commands (Ctrl+K)</button>
          <button type="button" className="danger small" onClick={() => void actions.run("panic_stop", { route: null })}>Panic</button>
        </footer>
        <div className="toasts" aria-live="polite">
          {toasts.map((t) => (
            <div key={t.key} className={t.error ? "toast error" : "toast"} role={t.error ? "alert" : "status"}>
              <div><strong>{t.text}</strong>{t.count > 1 && ` (×${t.count})`}{t.detail && <div className="muted">{t.detail}</div>}</div>
              {t.undo && <button type="button" onClick={() => { t.undo?.(); dismiss(t.key); }}>Undo</button>}
              <button type="button" className="ghost" aria-label="Dismiss message" onClick={() => dismiss(t.key)}>✕</button>
            </div>
          ))}
        </div>
        {question && (
          <Dialog title={question.title} onClose={() => answer(false)}>
            <p>{question.body}</p>
            <div className="row end-actions">
              <button type="button" data-autofocus onClick={() => answer(false)}>Cancel</button>
              <button type="button" className="primary" onClick={() => answer(true)}>{question.action}</button>
            </div>
          </Dialog>
        )}
        {updates && <UpdateLog version={version} onClose={() => setUpdates(false)} />}
        {palette && (
          <Palette
            onClose={() => setPalette(false)}
            commands={[
              ...PAGES.map((p): [string, () => void] => [`Go to ${p}`, () => setPage(p)]),
              [snapshot.paused ? "Resume routing" : "Pause routing", () => void actions.run("set_paused", { paused: !snapshot.paused })],
              ["Panic: all notes off", () => void actions.run("panic_stop", { route: null })],
              ["Refresh devices", () => void actions.run("refresh")],
              ["Exit and stop routing", () => void actions.run("quit")],
            ]}
          />
        )}
      </div>
    </Context.Provider>
  );
}
