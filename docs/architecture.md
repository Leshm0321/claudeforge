# Architecture, 3P Boundaries & Patch Recipes

**English** | [简体中文](zh-CN/architecture.md) | [Back to README](../README.md)

---

## Build & Patch Pipeline

```mermaid
flowchart LR
    A["Official Channels / Winget / Local Package"] -->|"64KB streaming + SHA-256"| B["Pristine Backup Store (By Version)"]
    B -->|"Read clean app.asar"| C["Rust ASAR Parser & Recipe Engine (P1-P12)"]
    C -->|"Splice + Recompute Block/Header SHA-256"| D["Write & Re-Verify All Entries"]
    D -->|"Windows: Patch claude.exe hash & OPC<br/>macOS: Patch Info.plist & codesign"| E["Apply Locale Lock & Relaunch Claude"]
    E -->|"Log audit"| F["verify: chicago enabled=true"]
```

### How Idempotency Works
1. Every version (`18.35363.2.0`, `18.44023.0`, etc.) stores its unmodified `app.asar` and native host binary inside a version-isolated backup directory (`%LOCALAPPDATA%\ClaudeForge\backups\<version>` on Windows, `~/Library/Application Support/ClaudeForge/backups/<version>` on macOS).
2. Re-running `build` restores the clean backup first, applies [default-recipes.json](../recipes/default-recipes.json) in memory using SIMD `memmem` anchor windows, validates JS token balance, recomputes all block/header SHA-256 digests, and re-verifies every entry after disk write.

### Platform Integrity & Signing Caveats
- **macOS (Electron 45+)**: After patching `app.asar` and updating `Contents/Info.plist`, ClaudeForge recomputes the `ElectronAsarIntegrity` SHA-256 across all Mach-O slices of `Electron Framework` before `codesign`. Note that changing the signature (e.g., Anthropic Developer ID `Q6L2SF6YDW` → `adhoc`) invalidates prior macOS Accessibility/Screen Recording `csreq` grants; see [FAQ](faq.md#5-why-does-macos-computer-use-still-report-accessibility-permissions-are-still-not-granted-after-enabling-the-toggle).

---

## 3P / Third-Party Gateway Compatibility Scope

Capability matrix when running Claude Desktop against a pure `3p` / `custom-3p` API gateway:

| Category | Features | Technical Notes |
| :--- | :--- | :--- |
| **Restored by ClaudeForge** | **In-App Computer Use** (`mcp__computer-use__*`), **In-App Browser Use** (built-in Browser pane), **UI Locale Lock**, **Native Sandbox / Window Module** (`@ant/claude-native`) | Enabled via `P1`–`P12` recipes, OPC `%40` → `@` path repair, and pre-ready locale overrides. |
| **Available Natively** | Local **Code / Cowork sessions**, local file & shell execution, **Direct MCP Servers** (e.g., `chrome-devtools-mcp`, Playwright MCP), local **Skills / Plugins**, local scheduled tasks (`CCDScheduledTasks`), `/v1/models` discovery | Works out of the box in `3p` mode; `WebFetch` confirmation prompts and `third_party` Git confinement are intentional client safety boundaries. |
| **Requires Anthropic First-Party Backend** | **Remote Control** (web/mobile takeover), **Official `claude-in-chrome` Chrome Extension Bridge**, cloud chat sync / Library Sharing, **Voice STT WebSocket** (`voice_stream`), remote GrowthBook rollouts | Hard dependency on Anthropic's hosted backend. In particular, `claude-in-chrome` requires `wss://bridge.claudeusercontent.com` in 1p mode or mutual `api.anthropic.com` `localPairing` org certificates across both Desktop and the Chrome Web Store extension in 3p mode. |

---

## Patch Recipes (`recipes/default-recipes.json`)

Active manifest version: **`2026.12.04-v6`**

| Rule ID | Feature | Required | Description |
| :--- | :--- | :---: | :--- |
| `P1_static_table` | CU & BU | Yes | Injects `4293378213`, `36693946`, `40173473`, `1291166712` (`chicago_config`) & `18.x` gates (`2486083521`, `2461748452`, `3957786596`, `384090781`) |
| `P2_selector` | BU | Yes | Forces built-in browser selector truthy (`legacy` and `selfHostedSessions`) |
| `P3_renderer_bootstrap` | CU & BU | Yes | Enables `745998442` and `709117870` in renderer GrowthBook defaults |
| `P4_build_config` | BU | Yes | Sets `builtinBrowserEnabled: !0` in `rendererConfig` / `buildConfig` |
| `P5_dramatic_shrimp` | BU | Yes | Sets Cowork org flag `dramatic_shrimp` to `"available"` |
| `P6_cowork_browser_available` | BU | Yes | Forces `isCoworkBrowserAvailable()` to `return !0` |
| `P7_chicago_device_management` | CU (18.x) | No | Bypasses 3p MDM gate (`allowedByDeviceManagement=true`) |
| `P8_locale_bootstrap` | Locale Lock | No | Reads `claudeforge-locale.txt` pre-ready to lock `--lang`, system language, and config |
| `P9_locale_guard` | Locale Lock | No | Intercepts post-boot `requestLocaleChange()` resets |
| `P10_browser_host_policy` | BU (18.x) | No | Unblocks 3p `builtinBrowserHostPolicy()` domain restriction (`return null`) |
| `P11_browser_enabled_method` | BU (18.x) | No | Forces 3p `builtinBrowserEnabled()` method to `return !0` |
| `P12_chicago_default_enabled` | CU (18.x) | No | Sets default `chicagoEnabled: !0` (users can still toggle off in Settings) |

> Rules `P7`–`P12` are marked `"required": false` so older Claude Desktop versions (`1.49585.0`, `2.7032.0.0`, `4.16336.0.0`, `6.x`) remain fully compatible.
