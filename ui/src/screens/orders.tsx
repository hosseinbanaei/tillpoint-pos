import { useEffect, useState } from "preact/hooks";
import { call } from "../api";
import { daysAgo, money, when } from "../format";
import { can, notify, errText } from "../state";
import { Button, Empty, Field, Input, Modal, Page, Select, useAction } from "../ui";

export function Orders() {
  const [from, setFrom] = useState(daysAgo(6));
  const [to, setTo] = useState(daysAgo(0));
  const [q, setQ] = useState("");
  const [rows, setRows] = useState<any[]>([]);
  const [open, setOpen] = useState<number | null>(null);
  const load = () => call("sales.list", { from, to, q }).then(setRows).catch((e) => notify(errText(e), "error"));
  useEffect(() => void load(), [from, to, q, open]);
  return (
    <Page title="Orders" sub="Sales history, receipts and returns.">
      <div class="filters">
        <Field label="From"><input type="date" value={from} onInput={(e) => setFrom((e.target as HTMLInputElement).value)} /></Field>
        <Field label="To"><input type="date" value={to} onInput={(e) => setTo((e.target as HTMLInputElement).value)} /></Field>
        <Field label="Receipt number"><Input value={q} onInput={setQ} placeholder="e.g. 000123" /></Field>
      </div>
      <div class="card flush">
        {!rows.length ? <Empty>No sales in this period.</Empty> : (
          <table class="tbl"><thead><tr><th>Receipt</th><th>Time</th><th>Cashier</th><th>Items</th><th>Paid with</th><th class="num">Total</th><th class="num">Refunded</th></tr></thead>
            <tbody>{rows.map((r) => <tr class="click" tabindex={0} onClick={() => setOpen(r.id)} onKeyDown={(e) => e.key === "Enter" && setOpen(r.id)}><td>{r.receipt_no}</td><td>{when(r.created_at)}</td><td>{r.cashier}</td><td>{r.items}</td><td>{r.methods}</td><td class="num">{money(r.total_cents)}</td><td class="num">{r.refunded_cents ? money(r.refunded_cents) : ""}</td></tr>)}</tbody></table>
        )}
      </div>
      {open !== null && <OrderModal id={open} onClose={() => setOpen(null)} />}
    </Page>
  );
}

function OrderModal({ id, onClose }: { id: number; onClose: () => void }) {
  const [sale, setSale] = useState<any>(null);
  const [text, setText] = useState("");
  const [returning, setReturning] = useState(false);
  const { run } = useAction();
  const load = () => {
    call("sales.get", { id }).then(setSale);
    call("sales.receipt", { id }).then((r) => setText(r.text));
  };
  useEffect(load, [id]);
  const left = sale?.lines.some((l: any) => l.returned_qty < l.qty);
  return (
    <Modal title={sale ? `Receipt ${sale.receipt_no}` : "Receipt"} onClose={onClose} wide
      footer={<>
        <Button kind="ghost" onClick={() => run(() => call("sales.reprint", { id }), "Sent to printer")}>Reprint</Button>
        {can("refund") && left && <Button kind="primary" onClick={() => setReturning(true)}>Return items</Button>}
      </>}>
      <pre class="receipt">{text}</pre>
      {returning && sale && <ReturnModal sale={sale} onClose={() => (setReturning(false), load())} />}
    </Modal>
  );
}

function ReturnModal({ sale, onClose }: { sale: any; onClose: () => void }) {
  const [qty, setQty] = useState<Record<number, number>>({});
  const methods = ["cash", ...sale.payments.map((p: any) => p.method).filter((m: string) => m !== "cash")];
  const [method, setMethod] = useState(sale.payments.find((p: any) => p.method !== "cash")?.method ?? "cash");
  const [reason, setReason] = useState("");
  const [restock, setRestock] = useState(true);
  const { busy, run } = useAction();
  const lines = Object.entries(qty).filter(([, n]) => n > 0).map(([id, n]) => ({ sale_line_id: Number(id), qty: n }));
  const est = sale.lines.reduce((s: number, l: any) => s + Math.round((l.total_cents * (qty[l.id] ?? 0)) / l.qty), 0);
  return (
    <Modal title="Return items" onClose={onClose} wide footer={<Button kind="primary" disabled={!lines.length || busy} onClick={async () => (await run(() => call("sales.refund", { sale_id: sale.id, lines, method, reason, restock }), "Return recorded")) && onClose()}>Refund ≈ {money(est)}</Button>}>
      <table class="tbl compact"><tbody>
        {sale.lines.map((l: any) => {
          const max = l.qty - l.returned_qty;
          return <tr><td>{l.name}<small class="muted"> · sold {l.qty}{l.returned_qty ? `, returned ${l.returned_qty}` : ""}</small></td><td class="num">{money(l.total_cents)}</td>
            <td class="num"><input class="mini" type="number" min={0} max={max} disabled={!max} value={qty[l.id] ?? 0} aria-label={`Return quantity for ${l.name}`} onInput={(e) => setQty({ ...qty, [l.id]: Math.max(0, Math.min(max, Number((e.target as HTMLInputElement).value) || 0)) })} /></td></tr>;
        })}
      </tbody></table>
      <div class="filters">
        <Field label="Refund to"><Select value={method} onChange={setMethod}>{[...new Set(methods)].map((m: any) => <option value={m}>{m === "cash" ? "Cash from drawer" : m}</option>)}</Select></Field>
        <Field label="Reason"><Input value={reason} onInput={setReason} maxLength={120} /></Field>
      </div>
      <label class="check"><input type="checkbox" checked={restock} onChange={(e) => setRestock((e.target as HTMLInputElement).checked)} /> Put items back in stock</label>
      <p class="muted">The exact refund is calculated from what was paid, including any discount and tax.</p>
    </Modal>
  );
}
