# Architecture

Current verified state of Tillpoint. Update this file when behaviour changes.

## Shape

```
UI (Preact)  --invoke("rpc")-->  Tauri shell  --\
UI (browser) --POST /rpc------>  bridge        ---> tillpoint_core::App::call(cmd, token, args) --> SQLite
UI (demo)    --wasm call------>  web           ---> the same call on an in-memory store (backups held in memory)
```

All logic lives in `core/`. `App::call` is the only entry point: it authenticates the session token, checks the
command's permission, runs the handler inside one `BEGIN IMMEDIATE` transaction and commits only on success.
The UI holds no business rules; it asks `sales.quote` for every cart total.

## Data

SQLite file `tillpoint.db` in the user data directory, WAL mode, `synchronous=FULL`, foreign keys on.
Migrations are numbered SQL files in `core/migrations/`, tracked with `PRAGMA user_version`, each applied in a
transaction; a database newer than the app is refused.

- Money is integer cents; tax rates are basis points. Rounding is half away from zero.
- A **variant** is the sellable and stockable unit; every product has at least one.
- `variants.stock` is a cache of `stock_movements`. Only `inventory::apply_movement` changes it, and
  `db.check` verifies cache == ledger.
- Sale lines snapshot name, SKU, price, tax rate and unit cost, so later edits never change history.
- Prices are tax-exclusive by default; `prices_include_tax` switches to inclusive. Order discounts are allocated
  across lines by largest remainder so shares always sum exactly. Refunds use cumulative rounding so the refunds of
  a line sum to its sold total.
- Card payments record an amount and optional approval reference only. No card data is captured or stored.

## Sales workflow

`checkout` (one transaction): require an open shift, price the cart, enforce the cashier discount limit, settle
payments (cash change computed), assign receipt number `<device>-<seq>`, write sale, lines, payments, stock
movements, outbox rows and audit entry. Any failure (e.g. insufficient stock on the last line) rolls everything
back, including the receipt counter. Printing happens after commit, so a printer fault never undoes a sale.

Shift cash expectation = opening float + cash sales (change excluded) + cash in - cash out - cash refunds.
Closing with a difference requires a note. One shift can be open at a time (one drawer per device).

## Security

- Passwords: Argon2id, minimum 8 characters; 5 failed sign-ins lock the account for 5 minutes.
- Sessions: random 256-bit token held in memory (browser: `sessionStorage`), 8 h idle expiry; permissions are
  re-read from the database on each call, so role changes and deactivation apply immediately.
- Permissions are checked in `app.rs::required_permission` for every command (default deny for unknown commands).
  Without `sales.view_all`, another user's sale is reported as not found, and quotes never carry purchase costs.
- Prices, quantities and payments have upper bounds, so money arithmetic cannot overflow.
- The preview server accepts command bodies only as `application/json`, which blocks cross-site form posts.
- Preview server binds 127.0.0.1 only and rejects foreign `Host` headers (DNS-rebinding guard); static files are
  canonicalised to stay inside the UI folder.
- Inputs are validated in the core (lengths, ranges, barcode check digits, setting allowlist). CSV export
  neutralises spreadsheet formulas. The UI sets a strict CSP.
- Audit log records sign-ins, sales, refunds, stock changes, shifts, cash movements, settings, backups, restores.

## Reliability

- Crash safety: SQLite WAL + transactions; the cart is drafted to the database on every change and restored.
- Startup runs `integrity_check` and `foreign_key_check`. If the file is damaged it is renamed
  `*.corrupt-<time>` together with its WAL, the newest valid backup is restored (or an empty store is created if
  none exists) and the UI shows a banner. A busy, unreadable or newer-schema database is never replaced; the app
  refuses to start instead.
- Backups: `VACUUM INTO` snapshots in `backups/` at startup, on shift close (10 newest `auto-*` kept) and on
  demand. Restore validates the file, takes a `pre-restore-*` snapshot first, then copies via SQLite's backup API.

## Hardware

See [HARDWARE.md](HARDWARE.md). Printer kinds: `simulated`, `device` (raw writes to a path), `network` (TCP 9100).
Status reports `reachable` only after a real open/connect succeeds; the simulated printer never claims hardware.

## Sync (groundwork)

Each syncable change writes `sync_outbox(entity, entity_id, op)` in the same transaction. `sync.pending` returns
the oldest unsent changes with current row data (children included) or a delete tombstone; `sync.ack` marks them
sent. Receipt numbers embed a per-device prefix so numbers do not collide across devices. No sync server is
bundled and the app does not contact any network service. Conflict rules, authentication and the server are future
work.

## Known limits

- Whole-unit quantities only (no weighed goods). One register/drawer per database.
- Roles are fixed (cashier, manager, admin); permissions are not editable in the UI.
- Profit estimate ignores variants without a cost and attributes returns to the day they happen.
- Receipt printing is ESC/POS text (ASCII); no logos or non-Latin code pages.
- Serial/USB-HID scanners and customer displays are not implemented; wedge scanners work out of the box.
- Windows and desktop-window builds are not verified in this repository's development environment (see BUILD.md).
