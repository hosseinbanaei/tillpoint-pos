import { effect, signal } from "@preact/signals";
import { call, setToken, token } from "./api";
import { currency } from "./format";

export type Perm = string;
export const user = signal<{ user_id: number; username: string; display_name: string; role: string; permissions: string[] } | null>(null);
export const settings = signal<Record<string, string>>({});
export const shift = signal<any>(null);
export const toast = signal<{ text: string; kind: "ok" | "error" } | null>(null);
export const route = signal(location.hash.slice(1) || "dashboard");

let toastTimer: number | undefined;
export function notify(text: string, kind: "ok" | "error" = "ok") {
  toast.value = { text, kind };
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (toast.value = null), kind === "error" ? 6000 : 2800);
}

export const can = (p: Perm) => !!user.value && (user.value.permissions as any).includes?.(p);

export function go(r: string) {
  location.hash = r;
}
window.addEventListener("hashchange", () => (route.value = location.hash.slice(1) || "dashboard"));

export async function refreshShift() {
  if (!can("shift.operate")) return;
  shift.value = await call("shifts.current");
}

export async function refreshSettings() {
  const s = await call<Record<string, string>>("settings.get");
  settings.value = s;
  currency.value = { symbol: s.currency_symbol || "$", code: s.currency || "USD" };
}

// An expired or rejected token drops the signed-in state, whichever call reports it.
effect(() => {
  if (token.value) return;
  user.value = null;
  shift.value = null;
});

/** Loads the signed-in user's context; resolves false when there is no valid session. */
export async function bootSession(): Promise<boolean> {
  if (!token.value) return false;
  try {
    const me = await call<any>("auth.me");
    user.value = { ...me, permissions: [...me.permissions] };
    await Promise.all([refreshSettings(), refreshShift()]);
    return true;
  } catch {
    return false;
  }
}

export async function signOut() {
  try {
    await call("auth.logout");
  } catch {}
  setToken(null);
}

export function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}
