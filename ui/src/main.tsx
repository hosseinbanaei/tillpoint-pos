import { render } from "preact";
import { useEffect, useState } from "preact/hooks";
import "./styles.css";
import { browserDemo, call } from "./api";
import { Catalog } from "./screens/catalog";
import { Inventory } from "./screens/inventory";
import { Orders } from "./screens/orders";
import { Reports } from "./screens/reports";
import { Settings } from "./screens/settings";
import { Shifts } from "./screens/shift";
import { Staff } from "./screens/staff";
import { Dashboard, Login, Setup } from "./screens/start";
import { Terminal } from "./screens/terminal";
import { bootSession, can, go, route, shift, signOut, toast, user } from "./state";
import { Logo } from "./ui";

const NAV: { id: string; label: string; perm: string | null; icon: string }[] = [
  { id: "dashboard", label: "Today", perm: null, icon: "M3 12l9-8 9 8M5 10v10h14V10" },
  { id: "terminal", label: "Sell", perm: "sell", icon: "M4 6h16l-2 9H6L4 6zM9 20h.01M17 20h.01" },
  { id: "orders", label: "Orders", perm: "sell", icon: "M6 3h12v18l-3-2-3 2-3-2-3 2V3zM9 8h6M9 12h6" },
  { id: "shifts", label: "Shift", perm: "shift.operate", icon: "M3 7h18v12H3zM3 11h18M8 15h3" },
  { id: "inventory", label: "Stock", perm: "inventory.view", icon: "M3 8l9-5 9 5v8l-9 5-9-5V8zM3 8l9 5 9-5M12 13v8" },
  { id: "catalog", label: "Catalog", perm: "catalog.manage", icon: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z" },
  { id: "reports", label: "Reports", perm: "reports.view", icon: "M5 20V10M12 20V4M19 20v-7" },
  { id: "staff", label: "Staff", perm: "users.manage", icon: "M9 11a3 3 0 100-6 3 3 0 000 6zM3 20c0-3 3-5 6-5s6 2 6 5M17 8a3 3 0 010 6M21 20c0-2-1-4-3-4.6" },
  { id: "settings", label: "Settings", perm: null, icon: "M12 15a3 3 0 100-6 3 3 0 000 6zM19 12l2-1-2-4-2 1-2-1V5H9v2L7 8 5 7 3 11l2 1v2l-2 1 2 4 2-1 2 1v2h6v-2l2-1 2 1 2-4-2-1v-2z" },
];

const SCREENS: Record<string, () => preact.JSX.Element> = {
  dashboard: Dashboard, terminal: Terminal, orders: Orders, shifts: Shifts, inventory: Inventory, catalog: Catalog, reports: Reports, staff: Staff, settings: Settings,
};

function Shell() {
  const items = NAV.filter((n) => !n.perm || can(n.perm));
  const Screen = SCREENS[route.value] && items.some((n) => n.id === route.value) ? SCREENS[route.value] : Dashboard;
  return (
    <div class="shell">
      <nav class="rail" aria-label="Main">
        <Logo small />
        {items.map((n) => (
          <a href={`#${n.id}`} class={route.value === n.id ? "on" : ""} aria-current={route.value === n.id ? "page" : undefined}>
            <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={n.icon} /></svg>
            <span>{n.label}</span>
          </a>
        ))}
        <div class="rail-foot">
          <button class="chip-status" onClick={() => go("shifts")} title="Shift status"><i class={shift.value ? "on" : ""} /> {shift.value ? "Shift open" : "No shift"}</button>
          <div class="who"><b>{user.value?.display_name}</b><small>{user.value?.role}</small></div>
          <button class="btn quiet inv" onClick={() => signOut()}>Sign out</button>
        </div>
      </nav>
      <main id="main"><Screen /></main>
    </div>
  );
}

function App() {
  const [state, setState] = useState<"loading" | "setup" | "login" | "ready" | "error">("loading");
  const [status, setStatus] = useState<any>(null);
  const [, bump] = useState(0);
  const init = async () => {
    try {
      const s = await call("app.status");
      setStatus(s);
      if (s.setup_required) return setState("setup");
      setState((await bootSession()) ? "ready" : "login");
    } catch {
      setState("error");
    }
  };
  useEffect(() => void init(), []);
  useEffect(() => {
    // A rejected token (expired session) drops the user back to the login screen.
    if (state === "ready" && !user.value) setState("login");
  });
  useEffect(() => void (user.value === null && bump((n) => n + 1)), [user.value]);

  return (
    <>
      <a class="skip" href="#main">Skip to content</a>
      {browserDemo && (
        <div class="banner demo-bar">
          Browser demo: the backend is simulated on your device. Nothing is charged, printed or sent, and everything resets on reload.{" "}
          <button class="link" onClick={() => location.reload()}>Reset demo</button>
        </div>
      )}
      {status?.recovery_notice && state !== "loading" && <div class="banner warn" role="alert">{status.recovery_notice}</div>}
      {state === "loading" && <main id="main" class="auth"><Logo /></main>}
      {state === "error" && <main id="main" class="auth"><div class="auth-card"><Logo /><p class="warn">Cannot reach the Tillpoint service.</p><button class="btn primary" onClick={init}>Retry</button></div></main>}
      {state === "setup" && <Setup onDone={init} />}
      {state === "login" && <Login demo={!!status?.demo} onDone={() => setState("ready")} />}
      {state === "ready" && user.value && <Shell />}
      {toast.value && <div class={`toast ${toast.value.kind}`} role="status">{toast.value.text}</div>}
    </>
  );
}

render(<App />, document.getElementById("app")!);
