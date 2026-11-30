// Mirrors of the Rust engine's serialised types.

export type Direction = "source" | "destination";
export interface EndpointRef { id: string; name: string }
export interface Endpoint extends EndpointRef {
  backend: string;
  direction: Direction;
  kind: "system" | "virtual" | "internal";
  ambiguous: boolean;
  open: boolean;
  muted: boolean;
  listening: boolean;
  messages: number;
  lastActivityMs: number | null;
  error: MidiError | null;
}

export interface MidiError {
  code: string;
  message: string;
  cause: string;
  nextStep: string;
  recoverable: boolean;
  endpointId: string | null;
  routeId: string | null;
  correlationId: number;
}

export type MessageClass =
  | "noteOn" | "noteOff" | "polyAftertouch" | "controlChange" | "programChange"
  | "channelPressure" | "pitchBend" | "systemCommon" | "systemRealTime" | "sysex" | "unknown";

export interface Range { min: number; max: number }
export interface Criteria {
  classes?: MessageClass[];
  channels?: number[];
  noteRange?: Range | null;
  notes?: number[];
  excludeNotes?: number[];
  velocity?: Range | null;
  controllers?: number[];
  excludeControllers?: number[];
  ccValue?: Range | null;
  program?: Range | null;
  pitch?: Range | null;
  sysexPrefix?: number[];
}

export interface FilterRule { id: string; name: string; enabled: boolean; action: "block" | "pass"; criteria: Criteria }
export interface FilterChain { mode: "blockList" | "allowList"; rules: FilterRule[] }

export type Curve =
  | { type: "linear" | "soft" | "hard" | "exponential" | "logarithmic" }
  | { type: "custom"; points: [number, number][] };

export type ValueOp =
  | { type: "keep" | "invert" }
  | { type: "fixed"; value: number }
  | { type: "offset"; amount: number }
  | { type: "scale"; factor: number }
  | { type: "remap"; inMin: number; inMax: number; outMin: number; outMax: number };

export type Action =
  | { type: "setChannel"; channel: number }
  | { type: "transpose"; semitones: number }
  | { type: "mapNote"; to: number }
  | { type: "mapNoteRange"; fromLow: number; toLow: number }
  | { type: "scaleVelocity"; factor: number; offset: number; min: number; max: number }
  | { type: "velocityCurve"; curve: Curve }
  | { type: "fixedVelocity"; velocity: number }
  | { type: "mapCc"; number: number | null; value: ValueOp }
  | { type: "mapProgram"; program: number }
  | { type: "pitchBend"; offset: number; scale: number }
  | { type: "block" }
  | { type: "duplicate"; count: number; channel: number | null; transpose: number }
  | { type: "normalizeNoteOff" };

export interface MappingRule {
  id: string;
  name: string;
  enabled: boolean;
  conditions: Criteria;
  action: Action;
  onNoMatch: "pass" | "block";
}

export interface Route {
  id: string;
  name: string;
  source: EndpointRef;
  destination: EndpointRef;
  enabled: boolean;
  muted: boolean;
  filter: FilterChain;
  mappings: MappingRule[];
  postFilter: FilterChain;
  channelMask: number;
  delayMs: number;
  allowCycle: boolean;
  createdMs: number;
  modifiedMs: number;
}

export type RouteState =
  | "active" | "disabled" | "muted" | "paused" | "unresolved" | "unavailable" | "blocked" | "tripped" | "degraded";

export interface RouteStatus {
  id: string;
  state: RouteState;
  detail: string;
  cyclic: boolean;
  counters: { sent: number; filtered: number; overflow: number; failed: number };
  sourceCandidates: EndpointRef[];
  destinationCandidates: EndpointRef[];
}

export interface PortDef { id: string; name: string; description: string; group: string; persistent: boolean; muted: boolean }
export interface Profile { id: string; name: string; ports: PortDef[]; routes: Route[]; restore: "restore" | "startPaused" }
export interface Preset { id: string; name: string; filter: FilterChain; mappings: MappingRule[] }

export interface Settings {
  theme: "system" | "light" | "dark";
  fontFamily: "segoeUi" | "calibri" | "verdana" | "georgia" | "consolas";
  cornerRadiusPx: number;
  titleBar: "system" | "standard" | "compact" | "centered" | "minimal" | "tall" | "quiet";
  windowControls: "right" | "left";
  sidebarCollapsed: boolean;
  closeToTray: boolean;
  closeNoticeShown: boolean;
  startAtLogin: boolean;
  startMinimized: boolean;
  reduceMotion: "system" | "reduced" | "full";
  maxSysexBytes: number;
  rateLimitPerSec: number;
  hopLimit: number;
  monitorEnabled: boolean;
  monitorHistory: number;
  monitorRatePerSec: number;
  portWarningThreshold: number;
}

export interface Config {
  schemaVersion: number;
  activeProfileId: string;
  settings: Settings;
  backendPreferences: { selection: "automatic" | "windowsMidiServices" | "legacy" | "thirdParty" };
  profiles: Profile[];
  presets: Preset[];
}

export interface BackendStatus {
  id: string;
  name: string;
  state: string;
  detail: string;
  version: string | null;
  capabilities: Record<string, boolean | number> | null;
}

export interface Latency { samples: number; medianUs: number; p95Us: number; p99Us: number; maxUs: number }

export interface StageTimings { ingressWait: Latency; processing: Latency; guard: Latency; filterAndMapping: Latency }
export type Congestion = "normal" | "elevated" | "delayed" | "critical";
export interface OutputStats { endpoint: string; name: string; sends: number; slowSends: number; dropped: number; failed: number; queueHighWater: number; queueLength: number; queueCapacity: number; oldestAgeUs: number; state: Congestion; wait: Latency; send: Latency }

export interface Snapshot {
  revision: number;
  state: "starting" | "ready" | "degraded" | "stopping" | "stopped" | "faulted";
  paused: boolean;
  uptimeMs: number;
  endpoints: Endpoint[];
  routes: RouteStatus[];
  backends: BackendStatus[];
  counters: Record<string, number>;
  latency: Latency;
  routeLatency: Record<string, Latency>;
  stages: StageTimings;
  outputs: OutputStats[];
  queues: { ingressCapacity: number; ingressHighWater: number; outputCapacity: number; outputHighWater: number };
  errors: { error: MidiError; count: number; timeMs: number }[];
  recorder: { recording: boolean; playing: boolean; events: number; durationMs: number; full: boolean };
  activeNotes: number;
  virtualProvider: boolean;
  publishedPorts: string[];
  config: Config;
  loadWarning: MidiError | null;
  staleDevices: string[];
}

export interface MonitorRow {
  seq: number;
  timeMs: number;
  kind: "ingress" | "egress" | "filtered" | "error";
  endpoint: string;
  route: string | null;
  channel: number | null;
  messageClass: MessageClass | null;
  summary: string;
  bytes: number[];
  length: number;
  status: string;
}
export interface MonitorBatch { rows: MonitorRow[]; lastSeq: number; sampledTotal: number; enabled: boolean }

export interface SourceNotes { source: string; held: number[]; struck: number[]; lastNote: number | null; velocity: number; count: number }

export interface SmfSummary { events: number; tracks: number; omittedRealTime: number; closedNotes: number }

export interface PreviewMessage { bytes: number[]; summary: string }
export interface Preview {
  input: PreviewMessage;
  steps: { ruleId: string; ruleName: string; matched: boolean; before: number[]; after: number[][] }[];
  outputs: PreviewMessage[];
  blockedAt: "channelMask" | "inputFilter" | "mapping" | "postFilter" | null;
  blockedRule: string | null;
}

export interface ImportPreview { name: string; routes: string[]; ports: string[]; unresolved: string[]; warnings: string[] }
