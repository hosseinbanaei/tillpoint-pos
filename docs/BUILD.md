# Build and packaging

## Verified in development

Linux x86-64, Rust 1.100, Node 26: `cargo test --workspace`, the UI build, and the browser journeys in `e2e/`.
The Tauri crate (`src-tauri/`) and the installers have **not been compiled or run locally**, because the
development machine has no WebKitGTK headers; CI is the first place they build. The crate is outside the root Cargo
workspace for that reason and has its own lockfile. Smoke-test an installer before shipping.

## Prerequisites

- Rust stable (1.85 or newer), Node 22.12 or newer.
- Linux (Debian/Ubuntu): `sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev librsvg2-dev libayatana-appindicator3-dev patchelf`
- Windows: Visual Studio Build Tools (C++ workload), WebView2 runtime (preinstalled on Windows 11; the installer
  downloads it otherwise). NSIS/MSI bundling needs the Windows toolchain: build on Windows or a Windows CI runner.
- SQLite is compiled in (`rusqlite` bundled); the only extra C toolchain need is a C compiler.

## Commands

```sh
npm run setup && npm install
npm run build        # runs the UI build, then tauri build
```

Outputs under `src-tauri/target/release/bundle/`: `.deb`, `.AppImage` (Linux); `.msi`, `-setup.exe` (Windows).
`.github/workflows/ci.yml` builds both on every push to `main` and on `v*` tags and keeps them as workflow
artifacts. It does not publish a release.

Older CPUs (no AVX2) are fine: nothing here needs it.

## Data locations

Linux `~/.local/share/app.tillpoint.desktop/` · Windows `%APPDATA%\app.tillpoint.desktop\`.
Contains `tillpoint.db`, `backups/` and `exports/`. Copy `backups/` somewhere off the machine regularly.

## Code signing

Installers are unsigned. Windows SmartScreen will warn until the NSIS/MSI is signed with a code-signing
certificate (Tauri `bundle.windows` signing options).
