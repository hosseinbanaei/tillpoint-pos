import { useEffect, useState } from "preact/hooks";
import { browserDemo, call, setToken } from "../api";
import { BarLabels, Bars, Button, Field, Input, Logo, Page, Stat, useAction } from "../ui";
import { bootSession, can, go, notify, shift } from "../state";
import { money, when } from "../format";
import { OpenShiftModal } from "./shift";

export function Setup({ onDone }: { onDone: () => void }) {
  const [step, setStep] = useState(0);
  const [v, setV] = useState({ store_name: "", currency: "USD", currency_symbol: "$", prices_include_tax: false, display_name: "", username: "", password: "", demo: true });
  const { busy, run } = useAction();
  const set = (k: string) => (x: string) => setV({ ...v, [k]: x });
  const steps = ["Your store", "Owner account", "Starting data"];
  const ok = [v.store_name.trim().length > 0 && v.currency.length > 0, v.display_name.trim() && v.username.trim().length >= 3 && v.password.length >= 8, true][step];
  const finish = async () => {
    if (!(await run(() => call("setup.complete", v)))) return;
    const r = await run(() => call("auth.login", { username: v.username, password: v.password }));
    if (r) (setToken(r.token), onDone());
  };
  return (
    <main id="main" class="auth">
      <div class="auth-card wide">
        <h1 class="sr-only">Set up Tillpoint</h1>
        <Logo />
        <p class="muted">Welcome. Three quick steps and the register is ready.</p>
        <ol class="steps">{steps.map((s, i) => <li class={i === step ? "on" : i < step ? "done" : ""}>{s}</li>)}</ol>
        {step === 0 && <>
          <Field label="Store name"><Input value={v.store_name} onInput={set("store_name")} autofocus /></Field>
          <div class="filters"><Field label="Currency code"><Input value={v.currency} onInput={set("currency")} maxLength={3} /></Field><Field label="Symbol"><Input value={v.currency_symbol} onInput={set("currency_symbol")} maxLength={3} /></Field></div>
          <label class="check"><input type="checkbox" checked={v.prices_include_tax} onChange={(e) => setV({ ...v, prices_include_tax: (e.target as HTMLInputElement).checked })} /> Shelf prices already include tax</label>
        </>}
        {step === 1 && <>
          <Field label="Your name"><Input value={v.display_name} onInput={set("display_name")} autofocus /></Field>
          <Field label="Username"><Input value={v.username} onInput={set("username")} /></Field>
          <Field label="Password" hint="At least 8 characters. Passwords are stored hashed (Argon2id)."><Input type="password" value={v.password} onInput={set("password")} /></Field>
        </>}
        {step === 2 && <>
          <label class="choice"><input type="radio" name="d" checked={v.demo} onChange={() => setV({ ...v, demo: true })} /><span><b>Load the demo store</b><small>A café with 26 products, 14 days of sales, staff accounts (mara, sam) and a purchase order. Good for exploring.</small></span></label>
          <label class="choice"><input type="radio" name="d" checked={!v.demo} onChange={() => setV({ ...v, demo: false })} /><span><b>Start empty</b><small>Add your own products and staff.</small></span></label>
        </>}
        <div class="row between">
          <Button kind="ghost" disabled={step === 0} onClick={() => setStep(step - 1)}>Back</Button>
          {step < 2 ? <Button kind="primary" disabled={!ok} onClick={() => setStep(step + 1)}>Continue</Button> : <Button kind="primary" disabled={busy} onClick={finish}>{busy ? "Setting up…" : "Finish setup"}</Button>}
        </div>
      </div>
    </main>
  );
}

export function Login({ demo, onDone }: { demo: boolean; onDone: () => void }) {
  const [u, setU] = useState("");
  const [p, setP] = useState("");
  const { busy, run } = useAction();
  const submit = async (user = u, pass = p) => {
    const r = await run(() => call("auth.login", { username: user, password: pass }));
    if (r) {
      setToken(r.token);
      if (await bootSession()) onDone();
    }
  };
  return (
    <main id="main" class="auth">
      <form class="auth-card" onSubmit={(e) => (e.preventDefault(), submit())}>
        <h1 class="sr-only">Sign in to Tillpoint</h1>
        <Logo />
        <Field label="Username"><Input value={u} onInput={setU} autofocus /></Field>
        <Field label="Password"><Input type="password" value={p} onInput={setP} /></Field>
        <Button kind="primary" size="lg" type="submit" disabled={busy || !u || !p}>Sign in</Button>
        {demo && <div class="demo-hint"><small>Demo accounts (password <code>tillpoint-demo</code>)</small>
          <div class="row">{browserDemo && <Button kind="ghost" onClick={() => submit("admin", "tillpoint-demo")}>Owner · admin</Button>}<Button kind="ghost" onClick={() => submit("sam", "tillpoint-demo")}>Cashier · sam</Button><Button kind="ghost" onClick={() => submit("mara", "tillpoint-demo")}>Manager · mara</Button></div></div>}
      </form>
    </main>
  );
}

export function Dashboard() {
  const [d, setD] = useState<any>(null);
  const [open, setOpen] = useState(false);
  const [hideGuide, setHideGuide] = useState(localStorage.getItem("tillpoint.guide") === "off");
  useEffect(() => void (can("reports.view") && call("reports.dashboard").then(setD).catch((e) => notify(e.message, "error"))), [shift.value?.id]);
  const week = d?.week ?? [];
  const today = d?.today;
  return (
    <Page title="Today" sub={new Date().toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" })}
      actions={shift.value ? <Button kind="primary" onClick={() => go("terminal")}>Go to terminal</Button> : can("shift.operate") ? <Button kind="primary" onClick={() => setOpen(true)}>Open shift</Button> : null}>
      {!hideGuide && can("shift.operate") && (
        <div class="card guide">
          <div class="row between"><h2>Getting started</h2><button class="link" onClick={() => (localStorage.setItem("tillpoint.guide", "off"), setHideGuide(true))}>Hide</button></div>
          <ol>
            <li class={shift.value ? "done" : ""}><b>Open a shift</b> with the cash in the drawer. <button class="link" onClick={() => (shift.value ? go("shifts") : setOpen(true))}>{shift.value ? "Open" : "Open now"}</button></li>
            <li><b>Make a sale</b> in the terminal: tap products, press F2 to search, or use Simulate scan. <button class="link" onClick={() => go("terminal")}>Terminal</button></li>
            <li><b>Check the receipt</b> and reprint it from Orders. <button class="link" onClick={() => go("orders")}>Orders</button></li>
            <li><b>Close the shift</b> and count the drawer. <button class="link" onClick={() => go("shifts")}>Shift & cash</button></li>
            <li><b>Back up</b> the database. <button class="link" onClick={() => go("settings")}>Settings</button></li>
          </ol>
        </div>
      )}
      {d && (
        <>
          <div class="stats">
            <Stat label="Net today" value={money(today?.net_cents ?? 0)} sub={`${today?.orders ?? 0} orders`} />
            <Stat label="Average basket" value={today?.orders ? money(Math.round(today.sales_cents / today.orders)) : "-"} />
            <Stat label="Stock to reorder" value={String(d.inventory.low + d.inventory.out)} sub={`${d.inventory.out} out of stock`} tone={d.inventory.low + d.inventory.out ? "warn" : ""} />
            <Stat label="Drawer" value={d.shift ? money(d.shift.totals.expected_cash_cents) : "Closed"} sub={d.shift ? `open since ${when(d.shift.opened_at)}` : "no open shift"} />
          </div>
          <div class="two">
            <div class="card"><h2>Last 7 days</h2><Bars data={week.map((w: any) => ({ label: w.day, value: w.net_cents, display: money(w.net_cents) }))} /><BarLabels labels={week.map((w: any) => w.day.slice(8))} /></div>
            <div class="card"><h2>Best sellers today</h2>
              {d.top_today.length ? <ol class="rank">{d.top_today.map((t: any) => <li><span>{t.name}</span><b>{t.units}</b></li>)}</ol> : <p class="muted">No sales yet today.</p>}</div>
          </div>
        </>
      )}
      {open && <OpenShiftModal onClose={() => setOpen(false)} />}
    </Page>
  );
}
