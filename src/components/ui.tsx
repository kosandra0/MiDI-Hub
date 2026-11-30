import { Component, useEffect, useId, useRef, type ReactNode } from "react";
import type { RouteState } from "../app/types";

export function Page({ title, description, actions, className, children }: { title: string; description: string; actions?: ReactNode; className?: string; children: ReactNode }) {
  return (
    <section className={className ? `page ${className}` : "page"} aria-labelledby="page-title">
      <header className="page-head">
        <div>
          <h1 id="page-title">{title}</h1>
          <p className="muted">{description}</p>
        </div>
        {actions && <div className="row">{actions}</div>}
      </header>
      {children}
    </section>
  );
}

export function Card({ title, children, actions }: { title?: string; children: ReactNode; actions?: ReactNode }) {
  return (
    <div className="card">
      {(title || actions) && (
        <div className="card-head">
          {title && <h2>{title}</h2>}
          {actions && <div className="row">{actions}</div>}
        </div>
      )}
      {children}
    </div>
  );
}

export function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <label className="field">
      <span>{label}</span>
      {children}
      {hint && <small className="muted">{hint}</small>}
    </label>
  );
}

export function Check({ label, checked, onChange, disabled }: { label: string; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return (
    <label className="check">
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span>{label}</span>
    </label>
  );
}

export function NumberInput({ value, min, max, step = 1, onChange }: { value: number; min: number; max: number; step?: number; onChange: (v: number) => void }) {
  return (
    <input
      type="number"
      value={Number.isFinite(value) ? value : 0}
      min={min}
      max={max}
      step={step}
      onChange={(e) => {
        const v = Number(e.target.value);
        if (Number.isFinite(v)) onChange(Math.min(max, Math.max(min, step === 1 ? Math.round(v) : v)));
      }}
    />
  );
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <strong>{title}</strong>
      {children && <div className="muted">{children}</div>}
    </div>
  );
}

const STATES: Record<string, [tone: string, shape: string, label: string]> = {
  active: ["good", "●", "Active"],
  ready: ["good", "●", "Ready"],
  disabled: ["quiet", "○", "Disabled"],
  muted: ["quiet", "◒", "Muted"],
  paused: ["quiet", "‖", "Paused"],
  stopped: ["quiet", "○", "Stopped"],
  notIncluded: ["quiet", "○", "Not included"],
  unsupportedOs: ["quiet", "○", "Unsupported on this Windows"],
  notInstalled: ["quiet", "○", "Not installed"],
  notImplemented: ["quiet", "○", "No adapter yet"],
  unresolved: ["warn", "▲", "Unresolved"],
  unavailable: ["bad", "■", "Unavailable"],
  blocked: ["warn", "▲", "Loop blocked"],
  tripped: ["bad", "■", "Breaker tripped"],
  degraded: ["warn", "▲", "Degraded"],
  faulted: ["bad", "■", "Faulted"],
  failed: ["bad", "■", "Failed"],
  normal: ["good", "●", "Normal"],
  elevated: ["warn", "▲", "Elevated"],
  delayed: ["warn", "▲", "Delayed"],
  critical: ["bad", "■", "Critical"],
};

/** State is conveyed by text and shape as well as colour. */
export function Badge({ state, label }: { state: RouteState | string; label?: string }) {
  const [tone, shape, text] = STATES[state] ?? ["quiet", "○", state];
  return (
    <span className={`badge ${tone}`}>
      <span aria-hidden="true">{shape}</span> {label ?? text}
    </span>
  );
}

export function Dialog({ title, onClose, children, wide }: { title: string; onClose: () => void; children: ReactNode; wide?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const dialog = ref.current;
    const previous = document.activeElement as HTMLElement | null;
    if (dialog && !dialog.open) dialog.showModal();
    // showModal focuses the Close button; React's autoFocus has already run by now.
    dialog?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => {
      dialog?.close();
      previous?.focus();
    };
  }, []);
  return (
    <dialog
      ref={ref}
      className={wide ? "wide" : undefined}
      aria-labelledby={id}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <div className="card-head">
        <h2 id={id}>{title}</h2>
        <button type="button" className="ghost" onClick={onClose}>
          Close
        </button>
      </div>
      {children}
    </dialog>
  );
}

export class ErrorBoundary extends Component<{ children: ReactNode }, { message: string | null }> {
  state = { message: null as string | null };
  static getDerivedStateFromError(error: unknown) {
    return { message: String(error) };
  }
  render() {
    if (this.state.message === null) return this.props.children;
    return (
      <div className="empty" role="alert">
        <strong>This screen could not be displayed.</strong>
        <div className="muted">MIDI routing continues in the engine. {this.state.message}</div>
        <button type="button" onClick={() => this.setState({ message: null })}>
          Try again
        </button>
      </div>
    );
  }
}
