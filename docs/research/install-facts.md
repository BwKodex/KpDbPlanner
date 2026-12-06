# Install facts per OS and build-from-source prerequisites

Research for issue #58 (map #55: README for KpDbPlanner). Sources: files in this repo at commit `db7148d`, and the official Tauri v2 docs (v2.tauri.app), fetched 2026-12-06. Tauri version in `Cargo.lock`: `tauri 2.12.7`, `wry 0.57.4`.

## Summary for the README

- Bundle config is `"targets": "all"`, so a release build produces every installer type Tauri supports on the build host's OS. The repo does not pick specific formats.
- There is no signing or notarization configuration and no release workflow. Until that changes, assume releases are **unsigned**, so the README needs Gatekeeper and SmartScreen first-run steps (see below).
- Linux runtime needs WebKitGTK 4.1 and GTK 3 (declared by the `.deb`).
- Build from source: Rust (stable), Node 22, Tauri system libraries; commands below.

## Bundle targets

Repo facts, `crates/kpdb-app/tauri.conf.json`:

- `productName` `KpDbPlanner`, `version` `0.1.0`, `identifier` `com.kodex.kpdbplanner`.
- `bundle.active: true`, `bundle.targets: "all"`, icons `icons/32x32.png`, `icons/128x128.png`, `icons/icon.icns`, `icons/icon.ico` (all exist in `crates/kpdb-app/icons/`).
- `build.features: ["shell"]` turns on the Tauri shell cargo feature automatically (comment in `ci.yml`).
- No `bundle.macOS`, `bundle.windows`, `bundle.linux` sections, no `signingIdentity`, no `certificateThumbprint`, no updater plugin or config.

Tauri config reference (https://v2.tauri.app/reference/config/): `targets` accepts `"all"`, a list, or one value; supported types are `deb`, `rpm`, `appimage`, `pacman`, `nsis`, `msi`, `app`, `dmg`; default is `"all"`. The page lists no per-platform defaults.

Inference (not stated by the repo): Tauri's distribution docs (https://v2.tauri.app/distribute/) group formats by OS as Linux: deb, rpm, AppImage (plus Snap, Flatpak, AUR, packaged separately); macOS: `.app` bundle and `.dmg`; Windows: NSIS `.exe` and WiX `.msi`. A bundler only builds formats for the host OS, so a matrix of three runners would yield Linux `.deb`, `.rpm`, `.AppImage`; macOS `.app`/`.dmg`; Windows `.msi` and NSIS `.exe`. Not confirmed because no release has been built. The `pacman` type is accepted by the config but was not verified as part of the Linux set.

Unknown: exact file names and which formats will be attached to releases. The README should link to `/releases/latest` with per-OS prose, as the map already decided.

## Signing and notarization

Repo facts: none configured. A grep for signing, notariz, certificate and updater across `tauri.conf.json`, `Cargo.toml`, `capabilities/`, `.github/`, `docs/` and `plan.txt` finds only an unrelated SQL Server `trust_server_certificate` test URL. The only workflow is `.github/workflows/ci.yml`, with no release or tag trigger (`push` on `main` and `integration/**`, plus `pull_request`). The `app` job builds with `tauri build --debug --no-bundle`, so CI never produces installers.

Consequences, per Tauri docs:

- macOS (https://v2.tauri.app/distribute/sign/macos/): signing is presented as needed for apps downloaded from a browser, to avoid a "broken app" warning. Notarization is required with a Developer ID Application certificate; free developer accounts cannot notarize and the app "will still show up as not verified". Ad-hoc signing helps on Apple Silicon (signing is required for internet-downloaded apps there) but users still must allow the app in Privacy & Security settings. The README should include a macOS first-run step (right-click Open, or allow under System Settings > Privacy & Security). Check the exact current dialog wording on a real machine when capturing screenshots.
- Windows (https://v2.tauri.app/distribute/sign/windows/): unsigned installers can trigger a SmartScreen "not trusted" warning that users can accept (More info > Run anyway is standard SmartScreen behaviour). With Smart App Control on in Windows 11, unknown unsigned apps can be blocked outright with no per-app override, which deserves a README note.
- Linux: no signing step is needed to run `.deb`, `.rpm` or `.AppImage`. AppImage needs the executable bit (general AppImage convention, not from the repo or fetched pages).

Unknown: whether the maintainer will get certificates or an Apple Developer account. Write the first-run steps as applying to "unsigned builds" so they can be dropped later.

## Runtime dependencies

- Windows: WebView2. Included in Windows 10 (1803+) and Windows 11; otherwise the Evergreen Bootstrapper (https://v2.tauri.app/start/prerequisites/).
- macOS: nothing beyond the OS (WKWebView). Secrets use the system Keychain (`keyring` with `apple-native`, `crates/kpdb-app/Cargo.toml`).
- Linux: the `.deb` declares `libwebkit2gtk-4.1-0` and `libgtk-3-0` (https://v2.tauri.app/distribute/debian/); `libappindicator3-1` only for apps that use the system tray (no tray feature appears in `Cargo.toml`; not verified). Stored secrets use the Secret Service over D-Bus (`keyring` features `sync-secret-service`, `vendored`, `crypto-rust`), so a running Secret Service (GNOME Keyring, KWallet) is likely needed for them (inference from the crate feature; behaviour without one not tested).
- Real-webview smoothness is measured only on macOS; Windows and Linux are unverified (`docs/perf-results.md`).

## Build-from-source prerequisites

- Rust: stable via rustup. CI uses `dtolnay/rust-toolchain@stable`; no `rust-toolchain` file and no `rust-version` in any `Cargo.toml` (edition 2021).
- Node: 22 (CI `actions/setup-node@v4`, `node-version: 22`); `package.json` has no `engines` field. npm is the package manager (`package-lock.json`, `npm ci` in CI).
- System libraries (https://v2.tauri.app/start/prerequisites/):
  - Windows: Microsoft C++ Build Tools with the "Desktop development with C++" workload; WebView2; Rust MSVC toolchain (`winget install --id Rustlang.Rustup`, `rustup default stable-msvc`). The VBSCRIPT optional feature is only needed for building MSI installers.
  - macOS: Xcode, or `xcode-select --install` for desktop-only; Rust via `curl --proto '=https' --tlsv1.2 https://sh.rustup.rs -sSf | sh`.
  - Debian/Ubuntu (matches the packages CI installs in `ci.yml`, which adds `xvfb` for tests only): `sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev`
  - Arch: `webkit2gtk-4.1 base-devel curl wget file openssl appmenu-gtk-module libappindicator-gtk3 librsvg xdotool`
  - Fedora: `webkit2gtk4.1-devel openssl-devel curl wget file libappindicator-gtk3-devel librsvg2-devel libxdo-devel`, plus `sudo dnf group install "c-development"`.
- The `keyring` Linux backend vendors libdbus ("only a C compiler is needed", comment in `crates/kpdb-app/Cargo.toml`), so `libdbus-1-dev` is not required.
- The CLI and core crates need only Rust and a C compiler. `cargo test --workspace` needs no webview libraries because the Tauri shell sits behind the off-by-default `shell` feature.

## Build and run commands

From the repo root (a Cargo workspace of eight crates):

- CLI: `cargo build --release -p kpdb-cli` produces `target/release/kpdb` (`[[bin]] name = "kpdb"`; `kpdb.exe` on Windows). `cargo install --path crates/kpdb-cli` should also work (`publish = false` does not block path installs; not run).
- Tests: `cargo test --workspace`.
- Desktop app, following the `app` CI job (working directory `crates/kpdb-app`):
  1. `npm ci`
  2. `npm run tauri -- build` builds the frontend (`beforeBuildCommand: npm run build`, which runs `tsc --noEmit && vite build`), the Rust binary with the `shell` feature, then bundles installers (`bundle.active` is true). CI uses `--debug --no-bundle`; add `--no-bundle` to get only the binary.
  3. The binary is `target/release/kpdb-app` (`kpdb-app.exe` on Windows) at the workspace root, as the CI `webview-perf` job runs it from there. Installers should land under `target/release/bundle/<type>/` (standard Tauri layout; not verified because nothing was bundled here).
- Dev mode: `npm run tauri -- dev` (`devUrl` `http://localhost:1420`, `beforeDevCommand: npm run dev`, Vite).
- CI smoke runs pass a Project folder path to the binary (`kpdb-app <project dir>`); whether that is a documented user-facing argument is unclear outside tests.

## Not verified or unknown

- No installer was built in this research, so bundle file names, formats and output paths are inferred.
- No release workflow, tags or GitHub Releases exist (map notes and `ci.yml`).
- Signing plans, minimum OS versions (`bundle.macOS.minimumSystemVersion` unset, so Tauri defaults apply), Linux distro support beyond what CI tests (`ubuntu-latest`), and which Windows installer will ship (NSIS and MSI are both built under `all`).
