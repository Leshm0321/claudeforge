# CLI Reference, Development & CI/CD

**English** | [简体中文](zh-CN/cli-and-dev.md) | [Back to README](../README.md)

---

## CLI Command Reference

All commands support the global `--json` flag for machine-readable automation output.

```bash
# Environment diagnosis (install path, signing identity, running copy, patch & log checks)
claudeforge diagnose
claudeforge --app-path "/Applications/Claude Magpie.app/Contents/Helpers/Claude.app" diagnose

# Check latest Stable official release
claudeforge check

# Fetch live official channels (Latest / Stable / Staggered) & Windows historical versions
claudeforge releases

# Idempotent build & patch
claudeforge build                        # Rebuild & patch from local install / pristine backup
claudeforge build --fetch-official       # Fetch latest Stable release and deploy + patch
claudeforge build --version 18.44023.0   # Fetch and build a specific official version
claudeforge build --package path/to.msix # Deploy & patch from a local .msix / .zip / .dmg
claudeforge build --patch-only --no-launch

# Dry-run, restore, log verification, backups & embedded recipes
claudeforge dry-run --asar "C:\Users\<you>\AppData\Local\ClaudeDesktop\app\resources\app.asar"
claudeforge restore
claudeforge restore --version 18.35363.2.0
claudeforge verify
claudeforge backups
claudeforge recipes

# Declared UI language lock & foreground polling scheduler
claudeforge locale
claudeforge locale --set en-US
claudeforge locale --set ""
claudeforge daemon --now
```

---

## Local Development & Packaging

### Prerequisites

- **Rust Toolchain**: `stable` (Edition 2024)
  - Windows: Visual Studio Build Tools (*Desktop development with C++*)
  - macOS: Xcode Command Line Tools
- **NSH CLI** (`0.8.1+`):
  ```bash
  # macOS / Linux
  curl -fsSL https://nsh.dev/install.sh | sh
  # Windows (PowerShell)
  irm https://nsh.dev/install.ps1 | iex
  ```
- *Optional* (single-file Windows Setup `.exe`): [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`)

### Dev & Build Commands

```bash
# Run Rust core & CLI unit tests
cargo test -p claudeforge-core -p claudeforge-cli

# Type-check & run headless NSH UI tests
nsh check
nsh test

# Launch desktop UI in dev mode
nsh run

# Build size-optimized Windows release bundle (dist/ClaudeForge & dist/ClaudeForge.zip)
powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1
```

---

## GitHub Actions CI/CD

- **`.github/workflows/ci.yml`**: Runs `cargo test` on Ubuntu, macOS, and Windows plus `nsh check` / `nsh test` on macOS and Windows for every push (`main` / `master`) and pull request.
- **`.github/workflows/release.yml`**: Triggered on `v*` tag pushes (e.g. `git tag v1.0.0 && git push origin v1.0.0`) or `workflow_dispatch`. Builds universal macOS (`.app` ZIP + CLI + `SHA256SUMS`) and Windows x64 (portable ZIP + single-file Inno Setup installer + CLI + `SHA256SUMS`), and publishes the GitHub Release automatically.

---

## Project Structure

```text
claudeforge/
├── .github/workflows/          # CI & dual-platform GitHub Release workflows
├── assets/                     # Application icon assets
├── crates/
│   ├── claudeforge-core/       # ASAR engine, recipes, release resolver, platform adapters, daemon
│   └── claudeforge-cli/        # CLI binary entrypoint
├── docs/                       # Architecture, CLI, CI/CD & FAQ documentation
├── recipes/                    # External patch manifest (default-recipes.json)
├── scripts/                    # Windows size-optimized packaging script
├── src/                        # NSH Rust native bridge (ForgeBridge)
├── App.tsx                     # Desktop UI
├── App.test.tsx                # Headless NSH UI tests
├── Cargo.toml                  # Cargo workspace manifest
├── LICENSE                     # MIT License
└── nsh.json                    # NSH app configuration
```
