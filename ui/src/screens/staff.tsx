import { useEffect, useState } from "preact/hooks";
import { call } from "../api";
import { when } from "../format";
import { errText, notify, user } from "../state";
import { Button, Empty, Field, Input, Modal, Page, Select, Tabs, useAction } from "../ui";

export function Staff() {
  const [tab, setTab] = useState("users");
  return (
    <Page title="Staff" sub="Accounts, roles and the activity trail.">
      <Tabs value={tab} onChange={setTab} tabs={[["users", "Accounts"], ["roles", "Roles & permissions"], ["audit", "Activity"]]} />
      {tab === "users" && <Users />}
      {tab === "roles" && <Roles />}
      {tab === "audit" && <Audit />}
    </Page>
  );
}

function Users() {
  const [rows, setRows] = useState<any[]>([]);
  const [edit, setEdit] = useState<any>(null);
  const load = () => call("users.list").then(setRows).catch((e) => notify(errText(e), "error"));
  useEffect(() => void load(), []);
  return (
    <>
      <div class="filters"><Button kind="primary" onClick={() => setEdit({ username: "", display_name: "", role: "cashier", password: "" })}>Add employee</Button></div>
      <div class="card flush"><table class="tbl"><thead><tr><th>Name</th><th>Username</th><th>Role</th><th><span class="sr-only">Actions</span></th></tr></thead>
        <tbody>{rows.map((u) => <tr><td>{u.display_name}{!u.active && <span class="pill">inactive</span>}</td><td>{u.username}</td><td>{u.role}</td><td><button class="link" onClick={() => setEdit(u)}>Edit</button></td></tr>)}</tbody></table></div>
      {edit && <UserModal u={edit} onClose={() => (setEdit(null), load())} />}
    </>
  );
}

function UserModal({ u, onClose }: { u: any; onClose: () => void }) {
  const [v, setV] = useState({ ...u, password: "" });
  const { busy, run } = useAction();
  const isNew = !u.id;
  const save = async () => {
    const r = isNew ? await run(() => call("users.create", v), "Account created")
      : await run(() => call("users.update", { id: u.id, display_name: v.display_name, role: v.role, active: v.active, password: v.password || undefined }), "Saved");
    if (r) onClose();
  };
  return (
    <Modal title={isNew ? "New employee" : `Edit ${u.username}`} onClose={onClose} footer={<Button kind="primary" disabled={busy} onClick={save}>Save</Button>}>
      <Field label="Display name"><Input value={v.display_name} onInput={(x) => setV({ ...v, display_name: x })} autofocus /></Field>
      {isNew && <Field label="Username" hint="Letters, digits, dot, dash, underscore."><Input value={v.username} onInput={(x) => setV({ ...v, username: x })} /></Field>}
      <Field label="Role"><Select value={v.role} onChange={(x) => setV({ ...v, role: x })}><option value="cashier">Cashier</option><option value="manager">Manager</option><option value="admin">Administrator</option></Select></Field>
      <Field label={isNew ? "Password" : "Reset password (leave blank to keep)"} hint="At least 8 characters."><Input type="password" value={v.password} onInput={(x) => setV({ ...v, password: x })} /></Field>
      {!isNew && u.id !== user.value?.user_id && <label class="check"><input type="checkbox" checked={v.active} onChange={(e) => setV({ ...v, active: (e.target as HTMLInputElement).checked })} /> Account active</label>}
    </Modal>
  );
}

const LABELS: Record<string, string> = {
  sell: "Sell at the terminal", "discount.unlimited": "Discounts above the cashier limit", refund: "Process returns and refunds", "sales.view_all": "See every cashier's sales",
  "catalog.manage": "Edit products, categories, tax rates, suppliers", "inventory.view": "View stock and suppliers", "inventory.adjust": "Adjust stock", "purchasing.manage": "Create and receive purchase orders",
  "shift.operate": "Open and close shifts, cash in/out", "shift.view_all": "View shift history and reports", "reports.view": "View reports and dashboard", "users.manage": "Manage staff accounts",
  "settings.manage": "Change settings, hardware and sync", "backup.manage": "Back up, restore and check the database", "audit.view": "View the activity log",
};

function Roles() {
  const [rows, setRows] = useState<any[]>([]);
  useEffect(() => void call("roles.list").then(setRows), []);
  const roles = ["cashier", "manager", "admin"];
  const has = (r: string, p: string) => rows.some((x) => x.role === r && x.permission === p);
  return (
    <div class="card flush"><table class="tbl"><thead><tr><th>Permission</th>{roles.map((r) => <th class="num">{r}</th>)}</tr></thead>
      <tbody>{Object.keys(LABELS).map((p) => <tr><td>{LABELS[p]}</td>{roles.map((r) => <td class="num">{has(r, p) ? "●" : <span class="muted">–</span>}</td>)}</tr>)}</tbody></table></div>
  );
}

function Audit() {
  const [rows, setRows] = useState<any[]>([]);
  useEffect(() => void call("audit.list", { limit: 300 }).then(setRows).catch((e) => notify(errText(e), "error")), []);
  return (
    <div class="card flush">{!rows.length ? <Empty>No activity recorded.</Empty> : <table class="tbl compact"><thead><tr><th>When</th><th>User</th><th>Action</th><th>Detail</th></tr></thead>
      <tbody>{rows.map((r) => <tr><td>{when(r.created_at)}</td><td>{r.username || "-"}</td><td>{r.action}</td><td>{r.detail}</td></tr>)}</tbody></table>}</div>
  );
}
