import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { MidiError } from "./types";

export interface Api {
  call<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  /** Subscribe to a backend event; returns an unsubscribe function. */
  on(event: string, handler: (payload: unknown) => void): () => void;
}

const unavailable: MidiError = {
  code: "IPC_UNAVAILABLE",
  message: "The MIDI engine is only available inside the MIDI Hub desktop app.",
  cause: "This page was opened without the engine.",
  nextStep: "Start the MIDI Hub application.",
  recoverable: false,
  endpointId: null,
  routeId: null,
  correlationId: 0,
};

export const tauriApi: Api = {
  call: (command, args) => (isTauri() ? invoke(command, args) : Promise.reject(unavailable)),
  on: (event, handler) => {
    if (!isTauri()) return () => {};
    const pending = listen(event, (e) => handler(e.payload));
    return () => void pending.then((off) => off());
  },
};

export function asError(value: unknown): MidiError {
  if (typeof value === "object" && value !== null && "code" in value && "message" in value) return value as MidiError;
  return { ...unavailable, code: "UI_ERROR", message: String(value), cause: "", nextStep: "Try again." };
}
