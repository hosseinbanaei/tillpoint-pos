import { signal } from "@preact/signals";

export const currency = signal({ symbol: "$", code: "USD" });

export function money(cents: number | null | undefined): string {
  if (cents == null) return "-";
  const abs = Math.abs(Math.round(cents));
  const s = `${currency.value.symbol}${Math.floor(abs / 100).toLocaleString("en-US")}.${String(abs % 100).padStart(2, "0")}`;
  return cents < 0 ? `-${s}` : s;
}

/** "12", "12.5", "12.50" -> cents; anything else -> null. */
export function parseMoney(text: string): number | null {
  const t = text.trim().replace(",", ".");
  if (!/^\d{1,9}(\.\d{1,2})?$/.test(t)) return null;
  return Math.round(parseFloat(t) * 100);
}

export const centsToInput = (c: number | null | undefined) => (c == null ? "" : (c / 100).toFixed(2));

export function when(iso: string | null | undefined): string {
  if (!iso) return "-";
  const d = new Date(iso);
  return d.toLocaleString("en-GB", { day: "2-digit", month: "short", hour: "2-digit", minute: "2-digit" });
}

export const dateOnly = (d: Date) => {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
};

export const daysAgo = (n: number) => dateOnly(new Date(Date.now() - n * 86400000));
export const pct = (bp: number) => `${(bp / 100).toFixed(bp % 100 ? 2 : 0)}%`;
