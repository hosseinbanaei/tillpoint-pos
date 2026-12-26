import { useEffect, useState } from "preact/hooks";
import { call } from "../api";
import { money, parseMoney, when } from "../format";
import { can, errText, notify } from "../state";
import { Button, Empty, Field, Input, Modal, Page, Select, Tabs, useAction } from "../ui";

export function Inventory() {
  const [tab, setTab] = useState("stock");
  return (
    <Page title="Inventory" sub="Stock levels, movements, suppliers and restocking.">
      <Tabs value={tab} onChange={setTab} tabs={[["stock", "Stock"], ["movements", "History"], ["orders", "Purchasing"], ["suppliers", "Suppliers"]]} />
      {tab === "stock" && <Stock />}
      {tab === "movements" && <Movements />}
      {tab === "orders" && <Purchasing />}
      {tab === "suppliers" && <Suppliers />}
    </Page>
  );
}

function Stock() {
  const [q, setQ] = useState("");
  const [low, setLow] = useState(false);
  const [rows, setRows] = useState<any[]>([]);
  const [adj, setAdj] = useState<any>(null);
  const load = () => call("inventory.stock", { q, low_only: low }).then(setRows).catch((e) => notify(errText(e), "error"));
  useEffect(() => void load(), [q, low]);
  return (
    <>
      <div class="filters"><Field label="Search"><Input value={q} onInput={setQ} placeholder="Name or SKU" /></Field>
        <label class="check"><input type="checkbox" checked={low} onChange={(e) => setLow((e.target as HTMLInputElement).checked)} /> Low stock only</label></div>
      <div class="card flush">
        {!rows.length ? <Empty>No matching items.</Empty> : <table class="tbl"><thead><tr><th>Product</th><th>SKU</th><th>Category</th><th class="num">On hand</th><th class="num">Reorder at</th><th class="num">Value at cost</th><th><span class="sr-only">Actions</span></th></tr></thead>
          <tbody>{rows.map((r) => <tr><td>{r.name}{r.label && ` · ${r.label}`}</td><td>{r.sku}</td><td>{r.category}</td>
            <td class={`num ${r.stock <= 0 ? "bad" : r.low ? "warnc" : ""}`}>{r.stock}{r.low ? <span class="pill warn">{r.stock <= 0 ? "out" : "low"}</span> : null}</td><td class="num">{r.reorder_level}</td><td class="num">{money((r.cost_cents ?? 0) * r.stock)}</td>
            <td>{can("inventory.adjust") && <button class="link" onClick={() => setAdj(r)}>Adjust</button>}</td></tr>)}</tbody></table>}
      </div>
      {adj && <AdjustModal row={adj} onClose={() => (setAdj(null), load())} />}
    </>
  );
}

function AdjustModal({ row, onClose }: { row: any; onClose: () => void }) {
  const [mode, setMode] = useState("count");
  const [qty, setQty] = useState("");
  const [reason, setReason] = useState("correction");
  const [note, setNote] = useState("");
  const { busy, run } = useAction();
  const n = qty.trim() === "" ? null : Number(qty);
  const ok = n !== null && Number.isInteger(n);
  return (
    <Modal title={`Adjust ${row.name}${row.label ? ` · ${row.label}` : ""}`} onClose={onClose} footer={<Button kind="primary" disabled={!ok || busy} onClick={async () => (await run(() => call("inventory.adjust", { variant_id: row.variant_id, mode, quantity: n, reason, note }), "Stock updated")) && onClose()}>Save</Button>}>
      <p class="muted">Currently {row.stock} on hand.</p>
      <div class="seg"><button class={mode === "count" ? "on" : ""} onClick={() => setMode("count")}>Set counted quantity</button><button class={mode === "delta" ? "on" : ""} onClick={() => setMode("delta")}>Add / remove</button></div>
      <Field label={mode === "count" ? "Counted quantity" : "Change (negative removes)"}><Input value={qty} onInput={setQty} inputMode="numeric" autofocus /></Field>
      <Field label="Reason"><Select value={reason} onChange={setReason}><option value="correction">Stock count correction</option><option value="damage">Damaged / expired</option><option value="adjustment">Other adjustment</option></Select></Field>
      <Field label="Note"><Input value={note} onInput={setNote} maxLength={120} /></Field>
    </Modal>
  );
}

function Movements() {
  const [rows, setRows] = useState<any[]>([]);
  useEffect(() => void call("inventory.movements", { limit: 300 }).then(setRows).catch((e) => notify(errText(e), "error")), []);
  return (
    <div class="card flush">
      {!rows.length ? <Empty>No movements yet.</Empty> : <table class="tbl"><thead><tr><th>When</th><th>Product</th><th>Reason</th><th class="num">Change</th><th class="num">Balance</th><th>By</th><th>Note</th></tr></thead>
        <tbody>{rows.map((m) => <tr><td>{when(m.created_at)}</td><td>{m.name}{m.label && ` · ${m.label}`}</td><td>{m.reason}</td><td class={`num ${m.delta < 0 ? "bad" : "ok"}`}>{m.delta > 0 ? `+${m.delta}` : m.delta}</td><td class="num">{m.balance_after}</td><td>{m.user}</td><td>{m.note}</td></tr>)}</tbody></table>}
    </div>
  );
}

function Purchasing() {
  const [rows, setRows] = useState<any[]>([]);
  const [make, setMake] = useState(false);
  const { run } = useAction();
  const load = () => call("purchasing.list").then(setRows).catch((e) => notify(errText(e), "error"));
  useEffect(() => void load(), []);
  return (
    <>
      <div class="filters">{can("purchasing.manage") && <Button kind="primary" onClick={() => setMake(true)}>New purchase order</Button>}</div>
      {!rows.length && <div class="card"><Empty>No purchase orders yet.</Empty></div>}
      {rows.map((po) => (
        <div class="card">
          <div class="row between"><h2>PO #{po.id} · {po.supplier} <span class={`pill ${po.status === "ordered" ? "warn" : ""}`}>{po.status}</span></h2>
            <div class="row"><b>{money(po.total_cents)}</b>
              {po.status === "ordered" && can("purchasing.manage") && <><Button kind="primary" onClick={async () => (await run(() => call("purchasing.receive", { id: po.id }), "Stock received")) && load()}>Receive all</Button>
                <Button kind="ghost" onClick={async () => (await run(() => call("purchasing.cancel", { id: po.id }), "Cancelled")) && load()}>Cancel</Button></>}</div></div>
          <table class="tbl compact"><tbody>{po.lines.map((l: any) => <tr><td>{l.name}{l.label && ` · ${l.label}`}</td><td>{l.sku}</td><td class="num">{po.status === "received" ? `${l.received_qty} of ${l.qty}` : l.qty}</td><td class="num">{money(l.unit_cost_cents)}</td></tr>)}</tbody></table>
          <small class="muted">Created {when(po.created_at)}{po.received_at && ` · received ${when(po.received_at)}`}{po.note && ` · ${po.note}`}</small>
        </div>
      ))}
      {make && <PoModal onClose={() => (setMake(false), load())} />}
    </>
  );
}

function PoModal({ onClose }: { onClose: () => void }) {
  const [sups, setSups] = useState<any[]>([]);
  const [sup, setSup] = useState("");
  const [note, setNote] = useState("");
  const [lines, setLines] = useState<{ variant_id: number; name: string; qty: number; cost: string }[]>([]);
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<any[]>([]);
  const { busy, run } = useAction();
  useEffect(() => void call("catalog.suppliers").then((s) => (setSups(s.filter((x: any) => x.active)), s[0] && setSup(String(s[0].id)))), []);
  useEffect(() => void (q.trim() ? call("catalog.search", { q, limit: 6 }).then(setHits) : setHits([])), [q]);
  const valid = sup && lines.length && lines.every((l) => l.qty > 0 && parseMoney(l.cost) !== null);
  return (
    <Modal title="New purchase order" wide onClose={onClose} footer={<Button kind="primary" disabled={!valid || busy} onClick={async () => (await run(() => call("purchasing.create", { supplier_id: Number(sup), note, lines: lines.map((l) => ({ variant_id: l.variant_id, qty: l.qty, unit_cost_cents: parseMoney(l.cost) })) }), "Order created")) && onClose()}>Create order</Button>}>
      {!sups.length ? <p class="warn">Add a supplier first.</p> : <Field label="Supplier"><Select value={sup} onChange={setSup}>{sups.map((s) => <option value={s.id}>{s.name}</option>)}</Select></Field>}
      <Field label="Add product"><Input value={q} onInput={setQ} placeholder="Search by name, SKU or barcode" /></Field>
      <ul class="plain">{hits.map((h) => <li><button class="link" onClick={() => (setLines([...lines, { variant_id: h.variant_id, name: h.name + (h.label ? ` · ${h.label}` : ""), qty: 10, cost: "" }]), setQ(""))}>+ {h.name}{h.label && ` · ${h.label}`} <small class="muted">{h.sku}</small></button></li>)}</ul>
      {lines.length > 0 && <table class="tbl compact"><thead><tr><th>Product</th><th class="num">Qty</th><th class="num">Unit cost</th><th><span class="sr-only">Actions</span></th></tr></thead><tbody>
        {lines.map((l, i) => <tr><td>{l.name}</td><td class="num"><input class="mini" type="number" min={1} value={l.qty} onInput={(e) => setLines(lines.map((x, j) => (j === i ? { ...x, qty: Number((e.target as HTMLInputElement).value) } : x)))} /></td>
          <td class="num"><input class="mini wide" inputMode="decimal" placeholder="0.00" value={l.cost} onInput={(e) => setLines(lines.map((x, j) => (j === i ? { ...x, cost: (e.target as HTMLInputElement).value } : x)))} /></td><td><button class="link" onClick={() => setLines(lines.filter((_, j) => j !== i))}>Remove</button></td></tr>)}</tbody></table>}
      <Field label="Note"><Input value={note} onInput={setNote} maxLength={120} /></Field>
    </Modal>
  );
}

function Suppliers() {
  const [rows, setRows] = useState<any[]>([]);
  const [edit, setEdit] = useState<any>(null);
  const load = () => call("catalog.suppliers").then(setRows).catch((e) => notify(errText(e), "error"));
  useEffect(() => void load(), []);
  return (
    <>
      <div class="filters">{can("catalog.manage") && <Button kind="primary" onClick={() => setEdit({ name: "", contact: "", phone: "", email: "", notes: "" })}>Add supplier</Button>}</div>
      <div class="card flush">{!rows.length ? <Empty>No suppliers yet.</Empty> : <table class="tbl"><thead><tr><th>Name</th><th>Contact</th><th>Phone</th><th>Email</th><th><span class="sr-only">Actions</span></th></tr></thead>
        <tbody>{rows.map((s) => <tr><td>{s.name}{!s.active && <span class="pill">inactive</span>}</td><td>{s.contact}</td><td>{s.phone}</td><td>{s.email}</td><td>{can("catalog.manage") && <button class="link" onClick={() => setEdit(s)}>Edit</button>}</td></tr>)}</tbody></table>}</div>
      {edit && <SupplierModal s={edit} onClose={() => (setEdit(null), load())} />}
    </>
  );
}

function SupplierModal({ s, onClose }: { s: any; onClose: () => void }) {
  const [v, setV] = useState({ ...s });
  const set = (k: string) => (x: string) => setV({ ...v, [k]: x });
  const { busy, run } = useAction();
  return (
    <Modal title={s.id ? "Edit supplier" : "New supplier"} onClose={onClose} footer={<Button kind="primary" disabled={busy} onClick={async () => (await run(() => call("catalog.save_supplier", v), "Saved")) && onClose()}>Save</Button>}>
      <Field label="Name"><Input value={v.name} onInput={set("name")} autofocus /></Field>
      <Field label="Contact person"><Input value={v.contact} onInput={set("contact")} /></Field>
      <Field label="Phone"><Input value={v.phone} onInput={set("phone")} /></Field>
      <Field label="Email"><Input value={v.email} onInput={set("email")} /></Field>
      {s.id && <label class="check"><input type="checkbox" checked={v.active} onChange={(e) => setV({ ...v, active: (e.target as HTMLInputElement).checked })} /> Active</label>}
    </Modal>
  );
}
