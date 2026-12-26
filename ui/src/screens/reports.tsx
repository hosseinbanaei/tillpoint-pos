import { useEffect, useState } from "preact/hooks";
import { call } from "../api";
import { daysAgo, money } from "../format";
import { errText, notify } from "../state";
import { BarLabels, Bars, Button, Empty, Field, Page, Stat, Tabs, useAction } from "../ui";
import { Shifts } from "./shift";
import { Orders } from "./orders";

export function Reports() {
  const [tab, setTab] = useState("sales");
  return (
    <Page title="Reports" sub="Operational numbers from the local database.">
      <Tabs value={tab} onChange={setTab} tabs={[["sales", "Sales"], ["inventory", "Inventory"], ["shifts", "Shifts"], ["history", "Sales history"]]} />
      {tab === "sales" && <SalesReport />}
      {tab === "inventory" && <InventoryReport />}
      {tab === "shifts" && <Shifts />}
      {tab === "history" && <Orders />}
    </Page>
  );
}

function ExportButton({ kind, from, to, label }: { kind: string; from: string; to: string; label: string }) {
  const { busy, run } = useAction();
  const go = () =>
    run(async () => {
      const r = await call("reports.export", { kind, from, to });
      const a = document.createElement("a");
      a.href = URL.createObjectURL(new Blob([r.csv], { type: "text/csv" }));
      a.download = r.name;
      a.click();
      URL.revokeObjectURL(a.href);
      notify(`Saved ${r.path}`);
    });
  return <Button kind="ghost" onClick={go} disabled={busy}>{label}</Button>;
}

function SalesReport() {
  const [from, setFrom] = useState(daysAgo(29));
  const [to, setTo] = useState(daysAgo(0));
  const [daily, setDaily] = useState<any[]>([]);
  const [top, setTop] = useState<any[]>([]);
  const [pay, setPay] = useState<any[]>([]);
  useEffect(() => {
    Promise.all([call("reports.daily", { from, to }), call("reports.top_products", { from, to, limit: 8 }), call("reports.payments", { from, to })])
      .then(([d, t, p]) => (setDaily(d), setTop(t), setPay(p)))
      .catch((e) => notify(errText(e), "error"));
  }, [from, to]);
  const sum = (k: string) => daily.reduce((s, d) => s + (d[k] ?? 0), 0);
  const orders = sum("orders");
  const maxTop = Math.max(1, ...top.map((t) => t.units));
  return (
    <>
      <div class="filters">
        <Field label="From"><input type="date" value={from} onInput={(e) => setFrom((e.target as HTMLInputElement).value)} /></Field>
        <Field label="To"><input type="date" value={to} onInput={(e) => setTo((e.target as HTMLInputElement).value)} /></Field>
        <div class="row end"><ExportButton kind="daily" from={from} to={to} label="Daily CSV" /><ExportButton kind="sales" from={from} to={to} label="Sales CSV" /><ExportButton kind="top_products" from={from} to={to} label="Top products CSV" /></div>
      </div>
      <div class="stats">
        <Stat label="Net revenue" value={money(sum("net_cents"))} sub="sales minus refunds, tax included" />
        <Stat label="Orders" value={String(orders)} sub={orders ? `avg ${money(Math.round(sum("sales_cents") / orders))}` : ""} />
        <Stat label="Tax collected" value={money(sum("tax_cents"))} />
        <Stat label="Profit estimate" value={money(sum("profit_cents"))} sub="excludes products without a cost" />
      </div>
      <div class="card">
        <h2>Daily net revenue</h2>
        {!daily.length ? <Empty>No sales in this period.</Empty> : (
          <>
            <Bars data={daily.map((d) => ({ label: d.day, value: d.net_cents, display: money(d.net_cents) }))} />
            <BarLabels labels={[daily[0].day.slice(5), daily[daily.length - 1].day.slice(5)]} />
          </>
        )}
      </div>
      <div class="two">
        <div class="card">
          <h2>Top products</h2>
          {!top.length ? <Empty>Nothing sold.</Empty> : <ol class="hbars">{top.map((t) => <li><span class="hb-name">{t.name}</span><span class="hb-track"><i style={{ width: `${(t.units / maxTop) * 100}%` }} /></span><b>{t.units}</b><small>{money(t.revenue_cents)}</small></li>)}</ol>}
        </div>
        <div class="card">
          <h2>Payment breakdown</h2>
          <table class="tbl compact"><thead><tr><th>Method</th><th class="num">Received</th><th class="num">Refunded</th><th class="num">Net</th></tr></thead>
            <tbody>{pay.map((p) => <tr><td>{p.method}</td><td class="num">{money(p.received_cents)}</td><td class="num">{money(p.refunded_cents)}</td><td class="num">{money(p.received_cents - p.refunded_cents)}</td></tr>)}</tbody></table>
        </div>
      </div>
      <div class="card"><h2>Daily detail</h2>
        <table class="tbl"><thead><tr><th>Day</th><th class="num">Orders</th><th class="num">Sales</th><th class="num">Refunds</th><th class="num">Net</th><th class="num">Profit est.</th></tr></thead>
          <tbody>{[...daily].reverse().map((d) => <tr><td>{d.day}</td><td class="num">{d.orders}</td><td class="num">{money(d.sales_cents)}</td><td class="num">{money(d.refunds_cents)}</td><td class="num">{money(d.net_cents)}</td><td class="num">{money(d.profit_cents)}</td></tr>)}</tbody></table></div>
    </>
  );
}

function InventoryReport() {
  const [r, setR] = useState<any>(null);
  useEffect(() => void call("reports.inventory").then(setR).catch((e) => notify(errText(e), "error")), []);
  if (!r) return null;
  const s = r.summary;
  return (
    <>
      <div class="filters"><div class="row end"><ExportButton kind="inventory" from="" to="" label="Inventory CSV" /></div></div>
      <div class="stats">
        <Stat label="Variants" value={String(s.variants)} sub={`${s.units} units on hand`} />
        <Stat label="Stock at cost" value={money(s.cost_value_cents)} />
        <Stat label="Stock at retail" value={money(s.retail_value_cents)} />
        <Stat label="Needs attention" value={String(s.low + s.out)} sub={`${s.out} out of stock`} tone={s.low + s.out ? "warn" : ""} />
      </div>
      <div class="card"><h2>Low or out of stock</h2>
        {!r.attention.length ? <Empty>Everything is above its reorder level.</Empty> : <table class="tbl"><thead><tr><th>Product</th><th>SKU</th><th class="num">On hand</th><th class="num">Reorder at</th></tr></thead>
          <tbody>{r.attention.map((a: any) => <tr><td>{a.name}{a.label && ` · ${a.label}`}</td><td>{a.sku}</td><td class={`num ${a.stock <= 0 ? "bad" : ""}`}>{a.stock}</td><td class="num">{a.reorder_level}</td></tr>)}</tbody></table>}</div>
    </>
  );
}
