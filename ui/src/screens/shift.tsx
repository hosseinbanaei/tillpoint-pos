import { useEffect, useState } from "preact/hooks";
import { call } from "../api";
import { money, parseMoney, when } from "../format";
import { can, refreshShift, shift } from "../state";
import { Button, Empty, Field, Input, Modal, Page, Stat, useAction } from "../ui";

export function OpenShiftModal({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState("100.00");
  const { busy, run } = useAction();
  const cents = parseMoney(text);
  return (
    <Modal title="Open shift" onClose={onClose} footer={<Button kind="primary" disabled={cents === null || busy} onClick={async () => (await run(() => call("shifts.open", { opening_cents: cents }), "Shift opened")) && (await refreshShift(), onClose())}>Open shift</Button>}>
      <Field label="Cash in the drawer" hint="Count the starting float and enter it here. It is the base for the closing reconciliation.">
        <Input value={text} onInput={setText} inputMode="decimal" autofocus />
      </Field>
    </Modal>
  );
}

function CashMoveModal({ kind, onClose }: { kind: "in" | "out"; onClose: () => void }) {
  const [text, setText] = useState("");
  const [reason, setReason] = useState("");
  const { busy, run } = useAction();
  const cents = parseMoney(text);
  const go = async () => (await run(() => call("shifts.cash_move", { kind, amount_cents: cents, reason }), "Cash movement recorded")) && (await refreshShift(), onClose());
  return (
    <Modal title={kind === "in" ? "Cash in (paid in)" : "Cash out (paid out)"} onClose={onClose} footer={<Button kind="primary" disabled={!cents || !reason.trim() || busy} onClick={go}>Record</Button>}>
      <form onSubmit={(e) => (e.preventDefault(), cents && reason.trim() && go())}>
        <Field label="Amount"><Input value={text} onInput={setText} inputMode="decimal" autofocus /></Field>
        <Field label="Reason"><Input value={reason} onInput={setReason} maxLength={120} placeholder={kind === "in" ? "Float top-up" : "Milk run, supplier cash…"} /></Field>
      </form>
    </Modal>
  );
}

function CloseModal({ current, onClose }: { current: any; onClose: () => void }) {
  const [text, setText] = useState("");
  const [note, setNote] = useState("");
  const { busy, run } = useAction();
  const counted = parseMoney(text);
  const expected = current.totals.expected_cash_cents;
  const diff = counted === null ? null : counted - expected;
  return (
    <Modal title="Close shift" onClose={onClose} wide footer={<Button kind="primary" disabled={counted === null || busy || (diff !== 0 && !note.trim())} onClick={async () => (await run(() => call("shifts.close", { counted_cents: counted, note }), "Shift closed")) && (await refreshShift(), onClose())}>Close shift</Button>}>
      <TotalsTable t={current.totals} />
      <Field label="Counted cash in the drawer"><Input value={text} onInput={setText} inputMode="decimal" autofocus /></Field>
      {diff !== null && <p class={diff === 0 ? "ok" : "warn"}>{diff === 0 ? "Drawer matches the expected cash." : `${diff > 0 ? "Over" : "Short"} by ${money(Math.abs(diff))}. Add a note to close.`}</p>}
      <Field label={diff ? "Note (required for a difference)" : "Note (optional)"}><Input value={note} onInput={setNote} maxLength={200} /></Field>
    </Modal>
  );
}

export function TotalsTable({ t }: { t: any }) {
  const rows: [string, number, boolean?][] = [
    ["Opening float", t.opening_cents], ["Cash sales", t.cash_sales_cents], ["Cash in", t.cash_in_cents], ["Cash out", -t.cash_out_cents], ["Cash refunds", -t.cash_refunds_cents],
  ];
  return (
    <table class="tbl compact">
      <tbody>
        {rows.map(([l, v]) => <tr><td>{l}</td><td class="num">{money(v)}</td></tr>)}
        <tr class="strong"><td>Expected cash</td><td class="num">{money(t.expected_cash_cents)}</td></tr>
        <tr class="muted"><td>Card sales (not in drawer)</td><td class="num">{money(t.card_sales_cents)}</td></tr>
        <tr class="muted"><td>Other tenders</td><td class="num">{money(t.other_sales_cents)}</td></tr>
        <tr class="muted"><td>Total sales ({t.sales_count})</td><td class="num">{money(t.sales_cents)}</td></tr>
      </tbody>
    </table>
  );
}

export function ShiftReport({ id, onClose }: { id: number; onClose: () => void }) {
  const [r, setR] = useState<any>(null);
  useEffect(() => void call("shifts.report", { id }).then(setR), [id]);
  return (
    <Modal title={`Shift #${id}`} onClose={onClose} wide>
      {r && <>
        <p class="muted">Opened {when(r.opened_at)} by {r.opened_by}{r.closed_at && ` · closed ${when(r.closed_at)} by ${r.closed_by}`}</p>
        <TotalsTable t={r.totals} />
        {r.status === "closed" && <p class={r.difference_cents ? "warn" : "ok"}>Counted {money(r.counted_cents)} · difference {money(r.difference_cents)}{r.note && ` · ${r.note}`}</p>}
        {r.movements.length > 0 && <><h3>Cash movements</h3><table class="tbl compact"><tbody>{r.movements.map((m: any) => <tr><td>{when(m.created_at)}</td><td>{m.kind === "in" ? "In" : "Out"}</td><td>{m.reason}</td><td>{m.user}</td><td class="num">{money(m.amount_cents)}</td></tr>)}</tbody></table></>}
      </>}
    </Modal>
  );
}

export function Shifts() {
  const [list, setList] = useState<any[]>([]);
  const [modal, setModal] = useState<null | "open" | "close" | "in" | "out">(null);
  const [view, setView] = useState<number | null>(null);
  const cur = shift.value;
  const load = () => can("shift.view_all") && call("shifts.list").then(setList);
  useEffect(() => void load(), [cur?.id]);
  // Sales and refunds made elsewhere change the drawer totals.
  useEffect(() => void refreshShift(), []);
  return (
    <Page title="Shift & cash" sub="One drawer, one open shift at a time.">
      {cur ? (
        <div class="card">
          <div class="row between"><h2>Open since {when(cur.opened_at)} · {cur.opened_by}</h2>
            <div class="row"><Button kind="ghost" onClick={() => setModal("in")}>Cash in</Button><Button kind="ghost" onClick={() => setModal("out")}>Cash out</Button><Button kind="primary" onClick={() => setModal("close")}>Close shift</Button></div></div>
          <div class="stats"><Stat label="Sales" value={money(cur.totals.sales_cents)} sub={`${cur.totals.sales_count} orders`} /><Stat label="Expected cash" value={money(cur.totals.expected_cash_cents)} /><Stat label="Card" value={money(cur.totals.card_sales_cents)} /></div>
          <TotalsTable t={cur.totals} />
        </div>
      ) : (
        <div class="card"><h2>No open shift</h2><p class="muted">Sales are blocked until a shift is open.</p><Button kind="primary" onClick={() => setModal("open")}>Open shift</Button></div>
      )}
      {can("shift.view_all") && (
        <div class="card">
          <h2>Shift history</h2>
          {!list.length ? <Empty>No shifts yet.</Empty> : (
            <table class="tbl"><thead><tr><th>#</th><th>Opened</th><th>Closed</th><th>By</th><th class="num">Expected</th><th class="num">Counted</th><th class="num">Difference</th><th><span class="sr-only">Actions</span></th></tr></thead>
              <tbody>{list.map((s) => <tr><td>{s.id}</td><td>{when(s.opened_at)}</td><td>{s.status === "open" ? <span class="pill">open</span> : when(s.closed_at)}</td><td>{s.opened_by}</td><td class="num">{money(s.expected_cents)}</td><td class="num">{money(s.counted_cents)}</td><td class={`num ${s.difference_cents ? "bad" : ""}`}>{s.status === "open" ? "-" : money(s.difference_cents)}</td><td><button class="link" onClick={() => setView(s.id)}>Report</button></td></tr>)}</tbody></table>
          )}
        </div>
      )}
      {modal === "open" && <OpenShiftModal onClose={() => (setModal(null), load())} />}
      {modal === "close" && cur && <CloseModal current={cur} onClose={() => (setModal(null), load())} />}
      {(modal === "in" || modal === "out") && <CashMoveModal kind={modal} onClose={() => setModal(null)} />}
      {view !== null && <ShiftReport id={view} onClose={() => setView(null)} />}
    </Page>
  );
}
