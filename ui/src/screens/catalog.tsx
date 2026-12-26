import { useEffect, useState } from "preact/hooks";
import { call } from "../api";
import { centsToInput, money, parseMoney, pct } from "../format";
import { errText, notify } from "../state";
import { Button, Empty, Field, Input, Modal, Page, Select, Tabs, useAction } from "../ui";

export function Catalog() {
  const [tab, setTab] = useState("products");
  return (
    <Page title="Catalog" sub="Products, variants, categories and tax rates.">
      <Tabs value={tab} onChange={setTab} tabs={[["products", "Products"], ["categories", "Categories"], ["taxes", "Tax rates"]]} />
      {tab === "products" && <Products />}
      {tab === "categories" && <Categories />}
      {tab === "taxes" && <Taxes />}
    </Page>
  );
}

function Products() {
  const [q, setQ] = useState("");
  const [rows, setRows] = useState<any[]>([]);
  const [edit, setEdit] = useState<any>(null);
  const [cats, setCats] = useState<any[]>([]);
  const load = () => call("catalog.products", { q }).then(setRows).catch((e) => notify(errText(e), "error"));
  useEffect(() => void load(), [q]);
  useEffect(() => void call("catalog.categories").then(setCats), []);
  const catName = (id: number | null) => cats.find((c) => c.id === id)?.name ?? "";
  return (
    <>
      <div class="filters"><Field label="Search"><Input value={q} onInput={setQ} placeholder="Name, SKU or barcode" /></Field>
        <Button kind="primary" onClick={() => setEdit({ name: "", category_id: null, tax_rate_id: null, supplier_id: null, active: true, variants: [blank()] })}>New product</Button></div>
      <div class="card flush">{!rows.length ? <Empty>No products.</Empty> : <table class="tbl"><thead><tr><th>Product</th><th>Category</th><th>Variants</th><th class="num">Price</th><th class="num">Stock</th><th><span class="sr-only">Actions</span></th></tr></thead>
        <tbody>{rows.map((p) => <tr><td>{p.name}{!p.active && <span class="pill">inactive</span>}</td><td>{catName(p.category_id)}</td><td>{p.variants.length > 1 ? p.variants.map((v: any) => v.label).join(", ") : p.variants[0]?.sku}</td>
          <td class="num">{p.variants.length > 1 ? `${money(Math.min(...p.variants.map((v: any) => v.price_cents)))}+` : money(p.variants[0]?.price_cents)}</td><td class="num">{p.variants.reduce((s: number, v: any) => s + v.stock, 0)}</td>
          <td><button class="link" onClick={() => setEdit(p)}>Edit</button></td></tr>)}</tbody></table>}</div>
      {edit && <ProductModal product={edit} onClose={() => (setEdit(null), load())} />}
    </>
  );
}

const blank = () => ({ id: null, label: "", sku: "", barcode: "", price: "", cost: "", reorder_level: 0, active: true, initial_stock: 0, stock: 0 });

function ProductModal({ product, onClose }: { product: any; onClose: () => void }) {
  const [p, setP] = useState({
    ...product,
    variants: product.variants.map((v: any) => ({ ...blank(), ...v, barcode: v.barcode ?? "", price: centsToInput(v.price_cents), cost: centsToInput(v.cost_cents) })),
  });
  const [cats, setCats] = useState<any[]>([]);
  const [taxes, setTaxes] = useState<any[]>([]);
  const [sups, setSups] = useState<any[]>([]);
  const { busy, run } = useAction();
  useEffect(() => void Promise.all([call("catalog.categories"), call("catalog.taxes"), call("catalog.suppliers").catch(() => [])]).then(([c, t, s]) => (setCats(c), setTaxes(t), setSups(s))), []);
  const setV = (i: number, k: string, v: any) => setP({ ...p, variants: p.variants.map((x: any, j: number) => (j === i ? { ...x, [k]: v } : x)) });
  const num = (v: string) => (v === "" ? null : Number(v));
  const save = async () => {
    const variants: any[] = [];
    for (const v of p.variants) {
      const price = parseMoney(String(v.price));
      const cost = v.cost === "" ? null : parseMoney(String(v.cost));
      if (price === null || (v.cost !== "" && cost === null)) return notify("Prices must look like 3.50", "error");
      variants.push({ id: v.id, label: v.label, sku: v.sku, barcode: v.barcode || null, price_cents: price, cost_cents: cost, reorder_level: Number(v.reorder_level) || 0, active: v.active, initial_stock: Number(v.initial_stock) || 0 });
    }
    if (await run(() => call("catalog.save_product", { id: p.id, name: p.name, category_id: p.category_id, tax_rate_id: p.tax_rate_id, supplier_id: p.supplier_id, active: p.active, variants }), "Product saved")) onClose();
  };
  return (
    <Modal title={p.id ? "Edit product" : "New product"} wide onClose={onClose} footer={<Button kind="primary" disabled={busy} onClick={save}>Save product</Button>}>
      <div class="filters">
        <Field label="Name"><Input value={p.name} onInput={(v) => setP({ ...p, name: v })} autofocus /></Field>
        <Field label="Category"><Select value={p.category_id ?? ""} onChange={(v) => setP({ ...p, category_id: num(v) })}><option value="">None</option>{cats.map((c) => <option value={c.id}>{c.name}</option>)}</Select></Field>
        <Field label="Tax rate"><Select value={p.tax_rate_id ?? ""} onChange={(v) => setP({ ...p, tax_rate_id: num(v) })}><option value="">No tax</option>{taxes.map((t) => <option value={t.id}>{t.name} ({pct(t.rate_bp)})</option>)}</Select></Field>
        <Field label="Supplier"><Select value={p.supplier_id ?? ""} onChange={(v) => setP({ ...p, supplier_id: num(v) })}><option value="">None</option>{sups.map((s) => <option value={s.id}>{s.name}</option>)}</Select></Field>
      </div>
      <h3>Variants</h3>
      <table class="tbl compact vt"><thead><tr><th>Label</th><th>SKU</th><th>Barcode</th><th>Price</th><th>Cost</th><th>Reorder at</th><th>{p.id ? "Stock" : "Opening stock"}</th><th>Active</th></tr></thead>
        <tbody>{p.variants.map((v: any, i: number) => <tr>
          <td><input value={v.label} placeholder="e.g. Large" onInput={(e) => setV(i, "label", (e.target as HTMLInputElement).value)} /></td>
          <td><input value={v.sku} onInput={(e) => setV(i, "sku", (e.target as HTMLInputElement).value)} /></td>
          <td><input value={v.barcode} inputMode="numeric" onInput={(e) => setV(i, "barcode", (e.target as HTMLInputElement).value)} /></td>
          <td><input class="short" value={v.price} inputMode="decimal" onInput={(e) => setV(i, "price", (e.target as HTMLInputElement).value)} /></td>
          <td><input class="short" value={v.cost} inputMode="decimal" onInput={(e) => setV(i, "cost", (e.target as HTMLInputElement).value)} /></td>
          <td><input class="short" type="number" min={0} value={v.reorder_level} onInput={(e) => setV(i, "reorder_level", (e.target as HTMLInputElement).value)} /></td>
          <td>{v.id ? <span>{v.stock}</span> : <input class="short" type="number" value={v.initial_stock} onInput={(e) => setV(i, "initial_stock", (e.target as HTMLInputElement).value)} />}</td>
          <td><input type="checkbox" checked={v.active} aria-label="Active" onChange={(e) => setV(i, "active", (e.target as HTMLInputElement).checked)} /></td></tr>)}</tbody></table>
      <div class="row"><Button kind="ghost" onClick={() => setP({ ...p, variants: [...p.variants, blank()] })}>Add variant</Button>
        <label class="check"><input type="checkbox" checked={p.active} onChange={(e) => setP({ ...p, active: (e.target as HTMLInputElement).checked })} /> Product active</label></div>
      <p class="muted">Barcodes with 8, 12 or 13 digits need a correct check digit. Change stock with Inventory → Adjust so every change is recorded.</p>
    </Modal>
  );
}

function Categories() {
  const [rows, setRows] = useState<any[]>([]);
  const [edit, setEdit] = useState<any>(null);
  const load = () => call("catalog.categories").then(setRows);
  useEffect(() => void load(), []);
  return (
    <>
      <div class="filters"><Button kind="primary" onClick={() => setEdit({ name: "", color: "#c9c2b4" })}>New category</Button></div>
      <div class="card flush">{!rows.length ? <Empty>No categories.</Empty> : <table class="tbl"><tbody>{rows.map((c) => <tr><td><i class="dot" style={{ background: c.color }} /> {c.name}</td><td><button class="link" onClick={() => setEdit(c)}>Edit</button></td></tr>)}</tbody></table>}</div>
      {edit && <SimpleModal title="Category" initial={edit} fields={[["name", "Name", "text"], ["color", "Colour", "color"]]} cmd="catalog.save_category" onClose={() => (setEdit(null), load())} />}
    </>
  );
}

function Taxes() {
  const [rows, setRows] = useState<any[]>([]);
  const [edit, setEdit] = useState<any>(null);
  const load = () => call("catalog.taxes").then(setRows);
  useEffect(() => void load(), []);
  return (
    <>
      <div class="filters"><Button kind="primary" onClick={() => setEdit({ name: "", rate: "" })}>New tax rate</Button></div>
      <div class="card flush"><table class="tbl"><tbody>{rows.map((t) => <tr><td>{t.name}{!t.active && <span class="pill">inactive</span>}</td><td class="num">{pct(t.rate_bp)}</td><td><button class="link" onClick={() => setEdit({ ...t, rate: String(t.rate_bp / 100) })}>Edit</button></td></tr>)}</tbody></table></div>
      <p class="muted">Changing a rate affects future sales only. Past receipts keep the rate they were sold with.</p>
      {edit && <SimpleModal title="Tax rate" initial={edit} fields={[["name", "Name", "text"], ["rate", "Rate (%)", "text"]]} cmd="catalog.save_tax" map={(v) => ({ id: v.id, name: v.name, rate_bp: Math.round(Number(v.rate) * 100), active: v.active ?? true })} onClose={() => (setEdit(null), load())} />}
    </>
  );
}

function SimpleModal(p: { title: string; initial: any; fields: [string, string, string][]; cmd: string; map?: (v: any) => any; onClose: () => void }) {
  const [v, setV] = useState(p.initial);
  const { busy, run } = useAction();
  return (
    <Modal title={p.title} onClose={p.onClose} footer={<Button kind="primary" disabled={busy} onClick={async () => (await run(() => call(p.cmd, p.map ? p.map(v) : v), "Saved")) && p.onClose()}>Save</Button>}>
      {p.fields.map(([k, label, type]) => <Field label={label}><input type={type as "text"} value={v[k]} onInput={(e) => setV({ ...v, [k]: (e.target as HTMLInputElement).value })} /></Field>)}
    </Modal>
  );
}
