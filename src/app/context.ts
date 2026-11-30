import { createContext, useContext } from "react";
import type { Api } from "./api";
import type { MidiError, Snapshot } from "./types";

export interface Toast { key: string; text: string; detail?: string; error: boolean; count: number; undo?: () => void }

export interface AppContext {
  api: Api;
  snapshot: Snapshot;
  /** False while the window is hidden: pages must stop polling. */
  visible: boolean;
  /**
   * Run an engine command, report failures and refresh. Resolves to
   * `{ ok: false }` after an error has been shown.
   */
  run<T>(command: string, args?: Record<string, unknown>): Promise<{ ok: true; value: T } | { ok: false; error: MidiError }>;
  notify(text: string, undo?: () => void): void;
  report(error: MidiError): void;
  confirm(question: { title: string; body: string; action: string }): Promise<boolean>;
}

export const Context = createContext<AppContext | null>(null);

export function useApp(): AppContext {
  const value = useContext(Context);
  if (!value) throw new Error("missing app context");
  return value;
}
