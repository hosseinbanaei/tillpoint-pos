import { effect, signal } from "@preact/signals";
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { call } from "../api";
import { centsToInput, money, parseMoney } from "../format";
import { can, errText, notify, settings, shift, user } from "../state";
import { Button, Empty, Field, Input, Modal, useAction } from "../ui";
import { OpenShiftModal } from "./shift";

type Disc = { kind: "percent"; bp: number } | { kind: "amount"; cents: number } | null;
type CartLine = { variant_id: number; qty: number; discount: Disc };
const cart = signal<{ lines: CartLine[]; order_discount: Disc }>({ lines: [], order_discount: null });
const quote = signal<any>(null);
const selected = signal<number | null>(null);

const emptyCart = () => (cart.value = { lines: [], order_discount: null });

// The next user starts with their own saved draft, not with the previous user's cart.
effect(() => {
  if (user.value) return;
  emptyCart();
  quote.value = null;
  selected.value = null;
});

async function requote() {
  const c = cart.value;
  if (!c.lines.length) return (quote.value = null);
  try {
    quote.value = await call("sales.quote", { lines: c.lines, order_discount: c.order_discount });
  } catch (e) {
    notify(errText(e), "error");
  }
}

function setCart(next: typeof cart.value) {
  cart.value = next;
  void requote();
  void call("draft.save", { payload: next.lines.length ? next : null }).catch(() => {});
}

function addVariant(v: any, qty = 1) {
  const lines = [...cart.value.lines];
  const i = lines.findIndex((l) => l.variant_id === v.variant_id && !l.discount);
  if (i >= 0) lines[i] = { ...lines[i], qty: lines[i].qty + qty };
  else lines.push({ variant_id: v.variant_id, qty, discount: null });
  selected.value = v.variant_id;
  setCart({ ...cart.value, lines });
}

async function scan(code: string) {
  try {
    addVariant(await call("catalog.lookup", { code }));
  } catch (e) {
    notify(errText(e), "error");
  }
}

function changeQty(idx: number, delta: number) {
  const lines = cart.value.lines.map((l, i) => (i === idx ? { ...l, qty: Math.max(0, Math.min(100000, l.qty + delta)) } : l)).filter((l) => l.qty > 0);
  setCart({ ...cart.value, lines });
}

export function Terminal() {
  const [q, setQ] = useState("");
  const [cat, setCat] = useState<number | null>(null);
  const [cats, setCats] = useState<any[]>([]);
  const [items, setItems] = useState<any[]>([]);
  const [modal, setModal] = useState<null | "pay" | "held" | "order-disc" | "open" | { line: number }>(null);
  const [done, setDone] = useState<any>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const loadItems = useRef(0);

  useEffect(() => {
    call("catalog.categories").then(setCats).catch(() => {});
    call("draft.get").then((d) => {
      if (d?.lines?.length && !cart.value.lines.length) {
        cart.value = d;
        void requote();
        notify("Restored the cart from before the last shutdown");
      }
    });
    void requote();
  }, []);

  useEffect(() => {
    const id = ++loadItems.current;
    const t = setTimeout(() => {
      call("catalog.search", { q, category_id: cat, limit: 80 }).then((r) => id === loadItems.current && setItems(r)).catch((e) => notify(errText(e), "error"));
    }, 120);
    return () => clearTimeout(t);
  }, [q, cat, done]);

  // Keyboard-wedge scanners type digits quickly and finish with Enter; catch that outside inputs.
  useEffect(() => {
    let buf = "";
    let last = 0;
    const onKey = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement).tagName;
      const typing = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
      if (e.key === "F2" || (e.key === "/" && !typing)) {
        e.preventDefault();
        searchRef.current?.focus();
      } else if (e.key === "F4" || (e.ctrlKey && e.key === "Enter")) {
        e.preventDefault();
        if (cart.value.lines.length && shift.value) setModal("pay");
      } else if (e.key === "F8") {
        e.preventDefault();
        void hold();
      }
      if (typing || modal) return;
      const now = Date.now();
      if (now - last > 80) buf = "";
      last = now;
      if (e.key === "Enter") {
        if (buf.length >= 4) (e.preventDefault(), void scan(buf));
        buf = "";
      } else if (e.key.length === 1 && /[\w.-]/.test(e.key)) buf += e.key;
      const idx = cart.value.lines.findIndex((l) => l.variant_id === selected.value);
      if (idx >= 0 && !buf) {
        if (e.key === "+" || e.key === "=") changeQty(idx, 1);
        if (e.key === "-") changeQty(idx, -1);
        if (e.key === "Delete") changeQty(idx, -1e6);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [modal]);

  const allowNeg = settings.value.allow_negative_stock === "1";
  const lines = cart.value.lines;

  async function hold() {
    if (!cart.value.lines.length) return;
    try {
      await call("held.save", { label: `${cart.value.lines.length} items`, payload: cart.value });
      emptyCart();
      quote.value = null;
      void call("draft.save", { payload: null });
      notify("Cart parked");
    } catch (e) {
      notify(errText(e), "error");
    }
  }

  function onSearchEnter() {
    const code = q.trim();
    if (!code) return;
    const exact = items.find((i) => i.barcode === code || i.sku.toLowerCase() === code.toLowerCase());
    if (exact) addVariant(exact);
    else if (items.length === 1) addVariant(items[0]);
    else if (/^\d{6,}$/.test(code)) void scan(code);
    else return;
    setQ("");
  }

  function simulateScan() {
    const pool = items.filter((i) => i.barcode);
    if (!pool.length) return notify("No products with barcodes to scan", "error");
    const pick = pool[Math.floor(Math.random() * pool.length)];
    notify(`Simulated scan: ${pick.barcode}`);
    void scan(pick.barcode);
  }

  if (!shift.value)
    return (
      <section class="page center">
        <div class="card narrow">
          <h1>Register is closed</h1>
          <p class="muted">Open a shift with the starting cash in the drawer to begin selling.</p>
          {can("shift.operate") ? <Button kind="primary" size="lg" onClick={() => setModal("open")}>Open shift</Button> : <p>Ask a manager to open a shift.</p>}
          {modal === "open" && <OpenShiftModal onClose={() => setModal(null)} />}
        </div>
      </section>
    );

  return (
    <div class="terminal">
      <h1 class="sr-only">Sell</h1>
      <div class="catalog-pane">
        <div class="search-row">
          <input ref={searchRef} class="search" placeholder="Search or scan a barcode  (F2)" value={q} aria-label="Search products" autofocus
            onInput={(e) => setQ((e.target as HTMLInputElement).value)} onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), onSearchEnter())} />
          <Button kind="ghost" onClick={simulateScan} title="Pick a random product with a barcode, as if scanned">Simulate scan</Button>
        </div>
        <div class="chips" role="group" aria-label="Categories">
          <button class={`chip ${cat === null ? "on" : ""}`} onClick={() => setCat(null)}>All</button>
          {cats.map((c) => (
            <button class={`chip ${cat === c.id ? "on" : ""}`} style={{ "--dot": c.color }} onClick={() => setCat(c.id)}>{c.name}</button>
          ))}
        </div>
        <div class="grid">
          {items.map((it) => {
            const out = it.stock <= 0 && !allowNeg;
            return (
              <button class={`tile ${out ? "out" : ""}`} style={{ "--dot": it.color }} disabled={out} onClick={() => addVariant(it)}>
                <span class="tile-name">{it.name}</span>
                {it.label && <span class="tile-label">{it.label}</span>}
                <span class="tile-foot">
                  <b>{money(it.price_cents)}</b>
                  <small class={it.stock <= it.reorder_level ? "low" : ""}>{it.stock <= 0 ? "Out" : `${it.stock} left`}</small>
                </span>
              </button>
            );
          })}
          {!items.length && <Empty>No products match.</Empty>}
        </div>
      </div>

      <aside class="cart-pane" aria-label="Cart">
        <header>
          <h2>Sale</h2>
          <div class="row">
            <Button kind="quiet" onClick={() => setModal("held")}>Parked</Button>
            <Button kind="quiet" onClick={hold} disabled={!lines.length} title="Park this cart (F8)">Park</Button>
            <Button kind="quiet" onClick={() => (emptyCart(), (quote.value = null), void call("draft.save", { payload: null }))} disabled={!lines.length}>Clear</Button>
          </div>
        </header>
        <ul class="lines">
          {quote.value?.lines.map((l: any, i: number) => (
            <li class={selected.value === l.variant_id ? "sel" : ""} onClick={() => (selected.value = l.variant_id)}>
              <div class="line-main">
                <span class="name">{l.name}</span>
                <b class="amt">{money(l.total_cents)}</b>
              </div>
              <div class="line-sub">
                <div class="qty" role="group" aria-label={`Quantity of ${l.name}`}>
                  <button aria-label="Decrease" onClick={() => changeQty(i, -1)}>−</button>
                  <output>{l.qty}</output>
                  <button aria-label="Increase" onClick={() => changeQty(i, 1)}>+</button>
                </div>
                <span class="muted">@ {money(l.unit_price_cents)}</span>
                <button class="link" onClick={() => setModal({ line: i })}>{l.discount_cents ? `−${money(l.discount_cents)}` : "Discount"}</button>
              </div>
            </li>
          ))}
          {!lines.length && <li class="empty-cart">Scan or tap a product to start.<br /><small>F2 search · F4 pay · F8 park · +/− quantity</small></li>}
        </ul>
        <footer class="totals">
          {quote.value && (
            <dl>
              <div><dt>Subtotal</dt><dd>{money(quote.value.subtotal_cents)}</dd></div>
              {quote.value.discount_cents > 0 && <div><dt>Discount</dt><dd>−{money(quote.value.discount_cents)}</dd></div>}
              <div><dt>{quote.value.tax_inclusive ? "Tax (included)" : "Tax"}</dt><dd>{money(quote.value.tax_cents)}</dd></div>
            </dl>
          )}
          <button class="link" disabled={!lines.length} onClick={() => setModal("order-disc")}>
            {cart.value.order_discount ? "Change order discount" : "Add order discount"}
          </button>
          <div class="grand"><span>Total</span><strong>{money(quote.value?.total_cents ?? 0)}</strong></div>
          <Button kind="primary" size="lg" disabled={!lines.length} onClick={() => setModal("pay")}>Charge  (F4)</Button>
        </footer>
      </aside>

      {modal === "pay" && quote.value && <PayModal total={quote.value.total_cents} onClose={() => setModal(null)} onDone={(r) => (setModal(null), setDone(r))} />}
      {modal === "held" && <HeldModal onClose={() => setModal(null)} />}
      {modal === "order-disc" && <DiscountModal title="Order discount" value={cart.value.order_discount} onClose={() => setModal(null)} onApply={(d) => (setCart({ ...cart.value, order_discount: d }), setModal(null))} />}
      {modal && typeof modal === "object" && "line" in modal && (
        <DiscountModal title="Line discount" value={cart.value.lines[modal.line]?.discount ?? null} onClose={() => setModal(null)}
          onApply={(d) => (setCart({ ...cart.value, lines: cart.value.lines.map((l, i) => (i === modal.line ? { ...l, discount: d } : l)) }), setModal(null))} />
      )}
      {done && <DoneModal result={done} onClose={() => (setDone(null), searchRef.current?.focus())} />}
    </div>
  );
}

function DiscountModal(p: { title: string; value: Disc; onClose: () => void; onApply: (d: Disc) => void }) {
  const [kind, setKind] = useState<"percent" | "amount">(p.value?.kind ?? "percent");
  const [text, setText] = useState(p.value ? (p.value.kind === "percent" ? String(p.value.bp / 100) : centsToInput(p.value.cents)) : "");
  const submit = () => {
    if (!text.trim()) return p.onApply(null);
    if (kind === "percent") {
      const n = Number(text);
      if (!(n >= 0 && n <= 100)) return notify("Enter a percentage from 0 to 100", "error");
      return p.onApply(n === 0 ? null : { kind, bp: Math.round(n * 100) });
    }
    const c = parseMoney(text);
    if (c === null) return notify("Enter an amount like 2.50", "error");
    p.onApply(c === 0 ? null : { kind, cents: c });
  };
  const max = settings.value.cashier_max_discount_pct;
  return (
    <Modal title={p.title} onClose={p.onClose} footer={<><Button kind="ghost" onClick={() => p.onApply(null)}>Remove</Button><Button kind="primary" onClick={submit}>Apply</Button></>}>
      <form onSubmit={(e) => (e.preventDefault(), submit())}>
        <div class="seg" role="group"><button type="button" class={kind === "percent" ? "on" : ""} onClick={() => setKind("percent")}>Percent</button><button type="button" class={kind === "amount" ? "on" : ""} onClick={() => setKind("amount")}>Amount</button></div>
        <Field label={kind === "percent" ? "Percent off" : "Amount off"} hint={can("discount.unlimited") ? undefined : `Your limit is ${max}% of the sale.`}>
          <Input value={text} onInput={setText} inputMode="decimal" autofocus placeholder={kind === "percent" ? "10" : "2.50"} />
        </Field>
      </form>
    </Modal>
  );
}

function HeldModal({ onClose }: { onClose: () => void }) {
  const [rows, setRows] = useState<any[] | null>(null);
  const load = () => call("held.list").then(setRows);
  useEffect(() => void load(), []);
  const resume = async (r: any) => {
    const payload = JSON.parse(r.payload);
    if (cart.value.lines.length) return notify("Park or clear the current cart first", "error");
    await call("held.delete", { id: r.id });
    setCart(payload);
    onClose();
  };
  return (
    <Modal title="Parked carts" onClose={onClose}>
      {rows && !rows.length && <Empty>Nothing parked.</Empty>}
      <ul class="plain">
        {rows?.map((r) => (
          <li class="row between"><span>{r.label || "Cart"} <small class="muted">{new Date(r.created_at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}</small></span>
            <span class="row"><Button kind="primary" onClick={() => resume(r)}>Resume</Button><Button kind="ghost" onClick={async () => (await call("held.delete", { id: r.id }), load())}>Delete</Button></span></li>
        ))}
      </ul>
    </Modal>
  );
}

type Pay = { method: "cash" | "card" | "other"; amount_cents: number; reference: string };

function PayModal(p: { total: number; onClose: () => void; onDone: (r: any) => void }) {
  const [pays, setPays] = useState<Pay[]>([]);
  const [method, setMethod] = useState<Pay["method"]>("cash");
  const [text, setText] = useState("");
  const [ref, setRef] = useState("");
  const { busy, run } = useAction();
  const paid = pays.reduce((s, x) => s + x.amount_cents, 0);
  const nonCash = pays.filter((x) => x.method !== "cash").reduce((s, x) => s + x.amount_cents, 0);
  const cashIn = pays.filter((x) => x.method === "cash").reduce((s, x) => s + x.amount_cents, 0);
  const remaining = Math.max(0, p.total - paid);
  const dueCash = p.total - nonCash;
  const covered = paid >= p.total;
  const change = Math.max(0, cashIn - dueCash);
  const entered = parseMoney(text) ?? (text === "" ? remaining : null);
  const quick = useMemo(() => {
    const set = new Set<number>([remaining]);
    for (const step of [500, 1000, 2000, 5000, 10000]) set.add(Math.ceil(remaining / step) * step);
    return [...set].filter((x) => x > 0).sort((a, b) => a - b).slice(0, 4);
  }, [remaining]);

  function add(amount: number) {
    if (amount <= 0) return;
    if (method !== "cash" && amount > remaining) return notify("Card and other payments cannot exceed the amount due", "error");
    setPays([...pays, { method, amount_cents: amount, reference: method === "cash" ? "" : ref.trim() }]);
    setText("");
    setRef("");
  }
  const complete = () =>
    run(async () => {
      const r = await call("sales.checkout", { lines: cart.value.lines, order_discount: cart.value.order_discount, payments: pays });
      emptyCart();
      quote.value = null;
      void call("draft.save", { payload: null });
      p.onDone({ ...r, change });
    });

  return (
    <Modal title="Take payment" onClose={p.onClose} wide>
      <div class="pay">
        <div class="pay-total"><span>Total due</span><strong>{money(p.total)}</strong>{pays.length > 0 && <small>{covered ? `Change ${money(change)}` : `Remaining ${money(remaining)}`}</small>}</div>
        <div class="seg lg" role="group" aria-label="Payment method">
          {(["cash", "card", "other"] as const).map((m) => <button class={method === m ? "on" : ""} onClick={() => setMethod(m)}>{m === "cash" ? "Cash" : m === "card" ? "Card terminal" : "Other"}</button>)}
        </div>
        {!covered && (
          <form onSubmit={(e) => (e.preventDefault(), entered !== null && add(entered))}>
            <Field label={method === "cash" ? "Cash received" : "Amount"}>
              <Input value={text} onInput={setText} inputMode="decimal" placeholder={centsToInput(remaining)} autofocus />
            </Field>
            {method !== "cash" && <Field label="Approval reference (optional)" hint={method === "card" ? "Take the card on your own terminal. Never type card numbers here." : undefined}><Input value={ref} onInput={setRef} maxLength={40} /></Field>}
            <div class="quick">
              {method === "cash" ? quick.map((c) => <button type="button" class="btn ghost" onClick={() => add(c)}>{c === remaining ? "Exact" : money(c)}</button>) : <button type="button" class="btn ghost" onClick={() => add(remaining)}>Full amount</button>}
              <Button type="submit" kind="ghost" disabled={entered === null || entered <= 0}>Add</Button>
            </div>
          </form>
        )}
        <ul class="plain pays">
          {pays.map((x, i) => <li class="row between"><span>{x.method === "card" ? "Card" : x.method === "cash" ? "Cash" : "Other"}{x.reference && <small class="muted"> · {x.reference}</small>}</span><span class="row"><b>{money(x.amount_cents)}</b><button class="link" onClick={() => setPays(pays.filter((_, j) => j !== i))}>Remove</button></span></li>)}
        </ul>
        <Button kind="primary" size="lg" disabled={!covered || busy} onClick={complete}>{busy ? "Saving…" : "Complete sale"}</Button>
      </div>
    </Modal>
  );
}

function DoneModal({ result, onClose }: { result: any; onClose: () => void }) {
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Enter" && onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, []);
  return (
    <Modal title="Sale complete" onClose={onClose} wide footer={<Button kind="primary" size="lg" onClick={onClose}>New sale (Enter)</Button>}>
      {result.change > 0 && <div class="change"><span>Change due</span><strong>{money(result.change)}</strong></div>}
      {result.print_error ? <p class="warn">Receipt not printed: {result.print_error}. The sale is saved; reprint it from Orders.</p> : <p class="muted">{settings.value.printer_kind === "simulated" ? "Receipt sent to the virtual printer (no hardware)." : "Receipt sent to the printer."}</p>}
      <pre class="receipt" aria-label="Receipt">{result.receipt}</pre>
    </Modal>
  );
}
