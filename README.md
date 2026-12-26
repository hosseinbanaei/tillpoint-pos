# Tillpoint

[![CI](https://github.com/hosseinbanaei/tillpoint-pos/actions/workflows/ci.yml/badge.svg)](https://github.com/hosseinbanaei/tillpoint-pos/actions/workflows/ci.yml)

**Live demo: <https://tillpoint.banaei.dev>** (public accounts `sam`, `mara`, `admin`; password `tillpoint-demo`)

Offline-first desktop point of sale for small shops and cafés. Rust + SQLite core, Tauri shell
(Windows and Linux), Preact interface. Selling never needs a network.

![Sales terminal](docs/screenshots/sell.png)

![Today dashboard](docs/screenshots/today.png)

## What is in the box

- **Sell**: touch and keyboard terminal, barcode lookup (keyboard-wedge scanners), search, categories, variants,
  line and order discounts, tax (exclusive or inclusive), split payments (cash, card terminal, other), change, parked
  carts, crash-safe cart draft.
- **Orders**: history, receipt preview, reprint, returns and refunds with exact tax/discount shares.
- **Stock**: ledger-backed stock, adjustments, low-stock alerts, suppliers, purchase orders and receiving.
- **Shifts**: opening float, cash in/out, close with cash reconciliation (a difference needs a note).
- **Reports**: dashboard, daily revenue, profit estimate (where cost is known), top sellers, payment breakdown,
  inventory value, shift summaries, CSV export.
- **Staff**: Argon2id passwords, roles with permissions enforced in the Rust core, lockout, activity log.
- **Safety**: transactional sales, WAL, integrity check, automatic backups, one-click restore, corruption recovery.
- **Hardware**: simulated printer and scanner for demos; real ESC/POS printing via device path or TCP.
- **Sync groundwork**: every change lands in a local outbox for a future multi-device service.

## Quick start (browser preview, no system libraries needed)

```sh
npm run setup            # installs ui dependencies
npm run preview          # builds the UI and serves it on http://127.0.0.1:5174
```

The preview runs the same Rust core and UI as the desktop app; only the window shell differs. Data goes to
`.local/data` (override with `TILLPOINT_DATA`, see `.env.example`). First launch shows a three-step setup; pick
"Load the demo store" for two weeks of history. Demo accounts (password `tillpoint-demo`): `sam` (cashier),
`mara` (manager). The admin account is the one you create in setup.

## Browser demo

<https://tillpoint.banaei.dev> runs the real Rust core compiled to WebAssembly with an in-memory
database: there is no server. Each visitor gets a private, seeded store that a reload resets. Public
accounts (password `tillpoint-demo`): `sam` (cashier), `mara` (manager), `admin` (owner). Printing,
the cash drawer and backup files are simulated; nothing leaves the browser.

```sh
rustup target add wasm32-unknown-unknown   # once; also needs wasm-pack and clang
npm run build:web                          # static site in ui/dist-demo
npx playwright test -c playwright.demo.config.ts
```

## Desktop app

```sh
npm install              # Tauri CLI
npm run dev              # window + hot reload
npm run build            # installers in src-tauri/target/release/bundle
```

Needs the Tauri system prerequisites (on Debian/Ubuntu: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libsoup-3.0-dev`,
`librsvg2-dev`, `build-essential`). See [docs/BUILD.md](docs/BUILD.md) for Windows, packaging and limits.

## Tests

```sh
cargo test --workspace   # unit and scenario tests through the same API the UI uses
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
npm --prefix ui run typecheck
npm run build --prefix ui && npm run e2e   # browser journeys; first run: npx playwright install chromium
```

CI (`.github/workflows/ci.yml`) runs these checks, a secret scan and the desktop installers for Linux and Windows.

## Layout

| Path | Purpose |
| --- | --- |
| `core/` | `tillpoint-core`: schema, migrations, all business logic, hardware adapters, tests |
| `src-tauri/` | Desktop shell (one `rpc` command into the core) |
| `bridge/` | Loopback preview server with the same command API |
| `ui/` | Preact + TypeScript interface |
| `web/` | WebAssembly entry point of the browser demo |
| `docs/` | Architecture, build and hardware notes |

More: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/HARDWARE.md](docs/HARDWARE.md).
