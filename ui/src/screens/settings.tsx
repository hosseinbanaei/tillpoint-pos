import { useEffect, useState } from "preact/hooks";
import { call } from "../api";
import { when } from "../format";
import { can, errText, notify, refreshSettings, settings, signOut } from "../state";
import { Button, Field, Input, Modal, Page, Select, Tabs, useAction } from "../ui";

export function Settings() {
  const [tab, setTab] = useState(can("settings.manage") ? "store" : "account");
  return (
    <Page title="Settings" sub="Store, hardware, data safety and sync.">
      <Tabs value={tab} onChange={setTab} tabs={[...(can("settings.manage") ? [["store", "Store"], ["hardware", "Hardware"]] : []), ...(can("backup.manage") ? [["data", "Backup & data"]] : []), ...(can("settings.manage") ? [["sync", "Sync"]] : []), ["account", "My account"]] as [string, string][]} />
      {tab === "store" && <Store />}
      {tab === "hardware" && <Hardware />}
      {tab === "data" && <Data />}
      {tab === "sync" && <Sync />}
      {tab === "account" && <Account />}
    </Page>
  );
}

function useSettingsForm(keys: string[]) {
  const [v, setV] = useState<Record<string, string>>(() => Object.fromEntries(keys.map((k) => [k, settings.value[k] ?? ""])));
  const { busy, run } = useAction();
  const save = async () => (await run(() => call("settings.set", v), "Settings saved")) && refreshSettings();
  return { v, set: (k: string) => (x: string) => setV({ ...v, [k]: x }), setBool: (k: string) => (e: Event) => setV({ ...v, [k]: (e.target as HTMLInputElement).checked ? "1" : "0" }), save, busy };
}

function Store() {
  const f = useSettingsForm(["store_name", "store_address", "currency", "currency_symbol", "prices_include_tax", "allow_negative_stock", "cashier_max_discount_pct", "receipt_footer"]);
  return (
    <div class="card">
      <div class="filters"><Field label="Store name"><Input value={f.v.store_name} onInput={f.set("store_name")} /></Field>
        <Field label="Currency code"><Input value={f.v.currency} onInput={f.set("currency")} maxLength={3} /></Field>
        <Field label="Currency symbol"><Input value={f.v.currency_symbol} onInput={f.set("currency_symbol")} maxLength={3} /></Field></div>
      <Field label="Address on receipts (one line per row)"><textarea rows={2} value={f.v.store_address} onInput={(e) => f.set("store_address")((e.target as HTMLTextAreaElement).value)} /></Field>
      <Field label="Receipt footer"><Input value={f.v.receipt_footer} onInput={f.set("receipt_footer")} /></Field>
      <Field label="Cashier discount limit (% of a sale)" hint="Larger discounts need a manager."><Input value={f.v.cashier_max_discount_pct} onInput={f.set("cashier_max_discount_pct")} inputMode="numeric" /></Field>
      <label class="check"><input type="checkbox" checked={f.v.prices_include_tax === "1"} onChange={f.setBool("prices_include_tax")} /> Shelf prices already include tax</label>
      <label class="check"><input type="checkbox" checked={f.v.allow_negative_stock === "1"} onChange={f.setBool("allow_negative_stock")} /> Allow selling items that show zero stock</label>
      <div><Button kind="primary" onClick={f.save} disabled={f.busy}>Save</Button></div>
    </div>
  );
}

function Hardware() {
  const f = useSettingsForm(["printer_kind", "printer_target", "printer_width", "open_drawer_on_cash"]);
  const [hw, setHw] = useState<any>(null);
  const [prints, setPrints] = useState<any[]>([]);
  const { run } = useAction();
  const refresh = () => Promise.all([call("hardware.status").then(setHw), call("hardware.simulated_prints").then(setPrints)]).catch((e) => notify(errText(e), "error"));
  useEffect(() => void refresh(), []);
  const p = hw?.printer;
  return (
    <>
      <div class="card">
        <h2>Receipt printer</h2>
        {p && <p class={p.simulated ? "muted" : p.reachable ? "ok" : "warn"}><b>{p.simulated ? "Simulated" : p.reachable ? "Reachable" : "Not reachable"}.</b> {p.detail}</p>}
        <div class="filters">
          <Field label="Type"><Select value={f.v.printer_kind} onChange={f.set("printer_kind")}><option value="simulated">Simulated (no hardware)</option><option value="device">Local device or shared printer path</option><option value="network">Network printer (TCP)</option></Select></Field>
          {f.v.printer_kind !== "simulated" && <Field label={f.v.printer_kind === "network" ? "Host:port" : "Device path"} hint={f.v.printer_kind === "network" ? "e.g. 192.168.1.50:9100" : "Linux /dev/usb/lp0 · Windows \\\\localhost\\ShareName"}><Input value={f.v.printer_target} onInput={f.set("printer_target")} /></Field>}
          <Field label="Receipt width (characters)"><Input value={f.v.printer_width} onInput={f.set("printer_width")} inputMode="numeric" /></Field>
        </div>
        <label class="check"><input type="checkbox" checked={f.v.open_drawer_on_cash === "1"} onChange={f.setBool("open_drawer_on_cash")} /> Open the cash drawer on cash sales</label>
        <div class="row"><Button kind="primary" onClick={async () => (await f.save(), refresh())}>Save</Button>
          <Button kind="ghost" onClick={async () => (await run(() => call("hardware.test_print"), "Test sent"), refresh())}>Test print</Button>
          <Button kind="ghost" onClick={async () => (await run(() => call("hardware.open_drawer"), "Drawer command sent"), refresh())}>Open drawer</Button></div>
        <p class="muted">Status shows only what can be checked: whether the device can be opened or the network port answers. Paper and power state are not readable.</p>
      </div>
      <div class="card"><h2>Barcode scanner</h2><p class="muted">{hw?.scanner.detail} In the terminal, scanned codes are matched against product barcodes and SKUs. Use <b>Simulate scan</b> on the terminal to try it without a scanner.</p></div>
      {p?.simulated && <div class="card"><h2>Virtual printer output</h2>{!prints.length ? <p class="muted">Nothing printed yet.</p> : <div class="slips">{prints.slice(0, 3).map((x) => <figure><figcaption>{x.kind} · {when(x.created_at)}</figcaption><pre class="receipt">{x.content}</pre></figure>)}</div>}</div>}
    </>
  );
}

function Data() {
  const [list, setList] = useState<any[]>([]);
  const [check, setCheck] = useState<any>(null);
  const [restore, setRestore] = useState<string | null>(null);
  const { run } = useAction();
  const load = () => call("backup.list").then(setList).catch((e) => notify(errText(e), "error"));
  useEffect(() => void load(), []);
  return (
    <>
      <div class="card">
        <h2>Backups</h2>
        <p class="muted">The database is a single local file. Backups are consistent snapshots; one is taken at startup and whenever a shift closes (the 10 newest automatic ones are kept).</p>
        <div class="row"><Button kind="primary" onClick={async () => (await run(() => call("backup.create"), "Backup created"), load())}>Back up now</Button>
          <Button kind="ghost" onClick={async () => setCheck(await run(() => call("db.check")))}>Check integrity</Button></div>
        {check && <p class={check.ok ? "ok" : "warn"}>{check.ok ? "Database and stock ledger are consistent." : check.problems.join(" · ")}</p>}
        <table class="tbl compact"><tbody>{list.map((b) => <tr><td>{b.name}</td><td class="num">{(b.bytes / 1024).toFixed(0)} KB</td><td><button class="link" onClick={() => setRestore(b.name)}>Restore</button></td></tr>)}</tbody></table>
      </div>
      {restore && (
        <Modal title="Restore backup" onClose={() => setRestore(null)} footer={<Button kind="danger" onClick={async () => { const r = await run(() => call("backup.restore", { name: restore }), "Restored"); if (r) { await signOut(); location.reload(); } }}>Restore and sign out</Button>}>
          <p>Everything recorded after <b>{restore}</b> was made will be replaced by the backup. The current state is saved first as a <i>pre-restore</i> backup so you can undo this.</p>
        </Modal>
      )}
    </>
  );
}

function Sync() {
  const [s, setS] = useState<any>(null);
  useEffect(() => void call("sync.status").then(setS).catch((e) => notify(errText(e), "error")), []);
  return (
    <div class="card"><h2>Multi-device sync</h2>
      {s && <><p><b>Mode: offline.</b> {s.note}</p>
        <dl class="kv"><div><dt>Device ID</dt><dd>{s.device_id}</dd></div><div><dt>Changes waiting</dt><dd>{s.pending}</dd></div><div><dt>Last confirmed</dt><dd>{s.last_synced_at ? when(s.last_synced_at) : "never"}</dd></div></dl></>}
      <p class="muted">Selling never depends on sync. Every change is also written to a local outbox in the same transaction, ready for a future sync service.</p>
    </div>
  );
}

function Account() {
  const [cur, setCur] = useState("");
  const [nw, setNw] = useState("");
  const { busy, run } = useAction();
  return (
    <div class="card narrow"><h2>Change password</h2>
      <Field label="Current password"><Input type="password" value={cur} onInput={setCur} /></Field>
      <Field label="New password" hint="At least 8 characters."><Input type="password" value={nw} onInput={setNw} /></Field>
      <Button kind="primary" disabled={busy || !cur || nw.length < 8} onClick={async () => (await run(() => call("auth.change_password", { current: cur, new: nw }), "Password changed")) && (setCur(""), setNw(""))}>Change password</Button>
    </div>
  );
}
