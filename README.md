# ClaudeForge

<p align="center">
  <strong>Cross-platform Claude Desktop official fetcher, loose-layout deployer &amp; 3P patch builder (macOS &amp; Windows)</strong>
</p>

<p align="center">
  <img alt="Platform" src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-1C1917?style=flat-square" />
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024%20Edition-D97757?style=flat-square" />
  <img alt="UI" src="https://img.shields.io/badge/UI-longbridge%2Fnsh%200.6.1-57534E?style=flat-square" />
  <img alt="Recipe" src="https://img.shields.io/badge/recipes-2026.12.04--v6-047857?style=flat-square" />
  <img alt="License" src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" />
</p>

<p align="center">
  <b>English</b> | <a href="README.zh-CN.md">简体中文</a> | <a href="README.ja.md">日本語</a>
</p>

---

**ClaudeForge** is a lightweight desktop utility and CLI built with **Rust + [longbridge/nsh](https://github.com/longbridge/nsh)** for Claude Desktop users running third-party API gateways (`3p` / `custom-3p` mode). It fetches official releases, keeps version-isolated clean backups, idempotently patches `app.asar` with full SHA-256 verification, and unlocks **Computer Use** and **Browser Use** locally.

---

## Features

- **Multi-Channel Official Fetcher**: Query live `Latest`, `Stable`, and `Staggered` channels plus Windows historical builds (`winget-pkgs`), and build any selected version.
- **Pure-Rust Idempotent ASAR Engine**: Zero Node.js/Electron dependencies; rebuilds from clean versioned backups with multi-variant recipes (`1.x`–`18.35363.2+`) and one-click rollback.
- **Computer Use & Browser Use Unlocked**: Enables static gates, bypasses `18.x` 3p MDM checks, unblocks `builtinBrowserHostPolicy`, and defaults `chicagoEnabled` to `true`.
- **Resilient Windows Loose MSIX**: Fixes OPC `%40` path encoding (`@ant/claude-native`), handles `CoworkVMService` file locks seamlessly, and updates `claude.exe` integrity hashes.
- **Declared UI Locale Lock & Scheduler**: Locks any declared locale (`en-US`, `ja-JP`, etc.) against post-launch overrides, with optional background polling.

---

## Quick Start

### 1. Prebuilt Releases
Download from [GitHub Releases](../../releases):
- **Windows**: `ClaudeForge-Setup-windows-x64.exe` (single-file installer), `ClaudeForge-windows-x64.zip` (portable), or `claudeforge-windows-x64.exe` (standalone CLI).
- **macOS**: `ClaudeForge-macos.zip` (`ClaudeForge.app`) or `claudeforge-macos` (standalone CLI).

### 2. GUI Workflow
1. Click **Fetch Release List** (or **Check Official Updates**) to pick a version and click **Build Selected Version**, or click **Build (Local)** for an existing install.
2. Choose your preferred language under **Claude UI Language** and restart Claude Desktop.
3. Click **Restore Original** anytime to revert to the unpatched backup.

### 3. Essential CLI
```bash
claudeforge diagnose                   # Check environment, patch & log status
claudeforge releases                   # List official channels & historical versions
claudeforge build --fetch-official     # Fetch latest Stable & deploy/patch
claudeforge build --version 18.44023.0 # Build a specific official version
claudeforge verify                     # Verify chicago enabled=true in main.log
```

---

## Documentation

- [Architecture, 3P Compatibility & Patch Recipes (`P1`–`P12`)](docs/architecture.md)
- [CLI Reference, Local Development & GitHub Actions CI/CD](docs/cli-and-dev.md)
- [Frequently Asked Questions (FAQ)](docs/faq.md)

---

## Disclaimer & License

- For local compatibility testing and version management of legally obtained software only. Not affiliated with Anthropic PBC.
- Licensed under the [MIT License](LICENSE).
