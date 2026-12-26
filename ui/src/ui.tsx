import type { ComponentChildren } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { errText, notify } from "./state";

export function Button(p: { children: ComponentChildren; onClick?: () => void; kind?: "primary" | "ghost" | "danger" | "quiet"; type?: "button" | "submit"; disabled?: boolean; title?: string; size?: "lg" }) {
  return (
    <button type={p.type ?? "button"} class={`btn ${p.kind ?? ""} ${p.size ?? ""}`} onClick={p.onClick} disabled={p.disabled} title={p.title}>
      {p.children}
    </button>
  );
}

/** Runs an async action, reporting failures as a toast. */
export function useAction() {
  const [busy, setBusy] = useState(false);
  const run = async (fn: () => Promise<unknown>, ok?: string): Promise<any> => {
    setBusy(true);
    try {
      const r = await fn();
      if (ok) notify(ok);
      return r === undefined ? true : r;
    } catch (e) {
      notify(errText(e), "error");
      return null;
    } finally {
      setBusy(false);
    }
  };
  return { busy, run };
}

export function Modal(p: { title: string; onClose: () => void; children: ComponentChildren; wide?: boolean; footer?: ComponentChildren }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const prev = document.activeElement as HTMLElement | null;
    const first = ref.current?.querySelector<HTMLElement>("input, select, textarea, button.primary");
    first?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") p.onClose();
      if (e.key === "Tab" && ref.current) {
        const f = [...ref.current.querySelectorAll<HTMLElement>("input, select, textarea, button, [tabindex='0']")].filter((x) => !(x as any).disabled);
        if (!f.length) return;
        const [a, z] = [f[0], f[f.length - 1]];
        if (e.shiftKey && document.activeElement === a) (e.preventDefault(), z.focus());
        else if (!e.shiftKey && document.activeElement === z) (e.preventDefault(), a.focus());
      }
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      prev?.focus?.();
    };
  }, []);
  return (
    <div class="scrim" onMouseDown={(e) => e.target === e.currentTarget && p.onClose()}>
      <div class={`modal ${p.wide ? "wide" : ""}`} role="dialog" aria-modal="true" aria-label={p.title} ref={ref}>
        <header>
          <h2>{p.title}</h2>
          <button class="btn quiet" aria-label="Close" onClick={p.onClose}>✕</button>
        </header>
        <div class="modal-body">{p.children}</div>
        {p.footer && <footer>{p.footer}</footer>}
      </div>
    </div>
  );
}

export function Field(p: { label: string; children: ComponentChildren; hint?: string }) {
  return (
    <label class="field">
      <span>{p.label}</span>
      {p.children}
      {p.hint && <small>{p.hint}</small>}
    </label>
  );
}

export function Input(p: { value: string | number; onInput: (v: string) => void; type?: string; placeholder?: string; autofocus?: boolean; inputMode?: any; maxLength?: number; required?: boolean }) {
  return <input value={p.value} type={(p.type ?? "text") as "text"} placeholder={p.placeholder} autofocus={p.autofocus} inputMode={p.inputMode} maxLength={p.maxLength} required={p.required} onInput={(e) => p.onInput((e.target as HTMLInputElement).value)} />;
}

export function Select(p: { value: string | number; onChange: (v: string) => void; children: ComponentChildren }) {
  return (
    <select value={p.value} onChange={(e) => p.onChange((e.target as HTMLSelectElement).value)}>
      {p.children}
    </select>
  );
}

export function Page(p: { title: string; actions?: ComponentChildren; children: ComponentChildren; sub?: string }) {
  return (
    <section class="page">
      <header class="page-head">
        <div>
          <h1>{p.title}</h1>
          {p.sub && <p class="muted">{p.sub}</p>}
        </div>
        <div class="row">{p.actions}</div>
      </header>
      {p.children}
    </section>
  );
}

export function Tabs(p: { tabs: [string, string][]; value: string; onChange: (v: string) => void }) {
  return (
    <div class="tabs" role="tablist">
      {p.tabs.map(([k, label]) => (
        <button role="tab" aria-selected={p.value === k} class={p.value === k ? "on" : ""} onClick={() => p.onChange(k)}>
          {label}
        </button>
      ))}
    </div>
  );
}

export function Empty(p: { children: ComponentChildren }) {
  return <p class="empty">{p.children}</p>;
}

export function Stat(p: { label: string; value: string; sub?: string; tone?: string }) {
  return (
    <div class={`stat ${p.tone ?? ""}`}>
      <span>{p.label}</span>
      <strong>{p.value}</strong>
      {p.sub && <small>{p.sub}</small>}
    </div>
  );
}

/** Accessible SVG bar chart; each bar carries a text label for screen readers. */
export function Bars(p: { data: { label: string; value: number; display: string }[]; height?: number }) {
  const h = p.height ?? 150;
  const max = Math.max(1, ...p.data.map((d) => d.value));
  const w = 100 / Math.max(1, p.data.length);
  return (
    <svg class="bars" viewBox={`0 0 100 ${h + 22}`} preserveAspectRatio="none" role="img" aria-label={p.data.map((d) => `${d.label}: ${d.display}`).join(", ")}>
      {p.data.map((d, i) => {
        const bh = Math.max(d.value > 0 ? 2 : 0, (d.value / max) * h);
        return (
          <g key={i}>
            <title>{`${d.label}: ${d.display}`}</title>
            <rect x={i * w + w * 0.18} y={h - bh} width={w * 0.64} height={bh} rx="1.2" class={i === p.data.length - 1 ? "bar now" : "bar"} />
          </g>
        );
      })}
    </svg>
  );
}

export function BarLabels(p: { labels: string[] }) {
  return <div class="bar-labels">{p.labels.map((l) => <span>{l}</span>)}</div>;
}

export function Logo({ small }: { small?: boolean }) {
  return (
    <span class={`logo ${small ? "small" : ""}`}>
      <svg viewBox="0 0 64 64" width={small ? 28 : 40} height={small ? 28 : 40} aria-hidden="true">
        <rect width="64" height="64" rx="16" fill="#ee5a24" />
        <path d="M14 40h36" stroke="#15231e" stroke-width="5" stroke-linecap="round" />
        <circle cx="42" cy="24" r="8" fill="#15231e" />
        <path d="M14 24h14" stroke="#15231e" stroke-width="5" stroke-linecap="round" />
      </svg>
      <b>Tillpoint</b>
    </span>
  );
}
