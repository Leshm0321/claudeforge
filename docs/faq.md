# Frequently Asked Questions (FAQ)

**English** | [简体中文](zh-CN/faq.md) | [Back to README](../README.md)

---

### 1. Why does the Windows portable folder contain an `nsh/` directory next to `ClaudeForge.exe`?

`ClaudeForge` is built with `longbridge/nsh`:
- On **macOS**, everything is bundled inside a single standard `ClaudeForge.app` package (`Contents/Resources/`).
- On **Windows**, the portable `nsh package` target compiles the Rust host into `ClaudeForge.exe` and writes the compiled TSX bytecode (`bundle.nshc`), metadata (`app.json`), and icons into the adjacent `nsh/` directory (~170 KB). `ClaudeForge.exe` loads `nsh/bundle.nshc` at startup, so both must remain together in the portable folder.

For a **single-file Windows experience**:
- Download **`ClaudeForge-Setup-windows-x64.exe`** from GitHub Releases (compiled from `dist/ClaudeForge.iss` via Inno Setup in CI).
- The CLI tool **`claudeforge-windows-x64.exe`** is always a standalone single-file executable with zero external folders.

---

### 2. Can patching Claude Desktop enable the official `claude-in-chrome` Chrome extension in 3p mode?

No—not with a Desktop-only patch. Source inspection of `index.chunk-DY4kCHeu.js` (`$Un()`, `xao()`, `Ioo()`, `usesHostedChromeBridge()`) shows:
- In `1p` mode, `claude-in-chrome` relays through Anthropic's hosted `wss://bridge.claudeusercontent.com`.
- In `3p` local-pipe mode (`chrome-native-host.exe`), both Claude Desktop and the official Chrome Web Store extension enforce mutual **`localPairing`** certificate/identity pairing issued by `api.anthropic.com` and pinned to an `orgUuid`.

Even if Desktop checks are bypassed, the Chrome Store extension refuses unpaired / unauthenticated Desktop endpoints.  
**Recommended alternatives**:
- Use ClaudeForge's unlocked **In-App Browser Use** pane for in-app web tasks.
- To drive your external Chrome browser against third-party API gateways, attach open-source MCP servers such as **`chrome-devtools-mcp`**, **Playwright MCP**, or **`browsermcp`**.

---

### 3. Why does first-time Windows deployment prompt for UAC elevation and Developer Mode?

Windows requires `AllowDevelopmentWithoutDevLicense` enabled and `Add-AppxPackage -Register` to launch a modified loose MSIX folder under Claude's AppX package identity. UAC is only prompted on first registration or when switching package versions; subsequent same-version rebuilds and locale switches require no elevation.

---

### 4. How does ClaudeForge handle `CoworkVMService` locking `cowork-svc.exe` on Windows?

Windows runs `CoworkVMService` (`NT AUTHORITY\SYSTEM`) in the background, holding a kernel image lock (`ERROR_ACCESS_DENIED` / `os error 5`) on `app/resources/cowork-svc.exe`. During extraction or cleanup, ClaudeForge:
- Skips overwriting locked files whose bytes are identical to the incoming package;
- Atomically renames locked files aside (`*.cfold.<pid>`) on NTFS when switching versions, allowing builds to succeed without stopping system services or rebooting.

---

### 5. Why does macOS Computer Use still report `Accessibility permission(s) are still not granted` after enabling the toggle?

macOS TCC stores not only the toggle and bundle ID (`com.anthropic.claudefordesktop`), but also a code-signing requirement (`csreq`). Official builds carry Anthropic's Developer ID (`TeamIdentifier=Q6L2SF6YDW`), whereas default re-signing uses ad-hoc signing (`Signature=adhoc`, `TeamIdentifier=not set`). **Official macOS grants cannot be inherited by a re-signed app.**

**How to recover via normal macOS settings (no TCC database edits or `tccutil reset`):**
1. **Quit** both Claude and any launcher wrapper (such as **Claude Magpie**).
2. Open **System Settings → Privacy & Security → Accessibility**.
3. Select the existing **`Claude`** entry and click **`−`** to **remove** the old Anthropic-signed entry (leaving it on does not re-bind the `csreq` requirement).
4. Click **`+`** and add the **exact `.app` bundle that actually runs** (inspect via `claudeforge diagnose`):
   - Standard install: `/Applications/Claude.app`
   - Claude Magpie nested copy: press `⌘⇧G` in the file picker and enter `/Applications/Claude Magpie.app/Contents/Helpers/Claude.app` (replace with your Magpie path).
5. Ensure the toggle is enabled, relaunch Claude/Magpie, and verify by requesting an actual **Computer Use screenshot** (not just `chicago enabled=true` in logs).

**Known limitations & re-patching behavior:**
- Default ad-hoc (`-`) generates a new `CDHash` each time ClaudeForge re-patches/re-signs, so updating/re-patching with ad-hoc signing generally requires repeating steps 1–5.
- If you configure a persistent local certificate in `macosSignIdentity` (`~/Library/Application Support/ClaudeForge/config.json`), you still cannot inherit Anthropic's official grant (you must remove & re-add once), but keeping a stable certificate chain avoids `CDHash` churn across future re-patches (requires real-device verification per macOS version).

---

### 6. What should I check when verifying Computer Use & Browser Use?

1. After ClaudeForge finishes and relaunches Claude Desktop, **start a fresh Code or Cowork session** (older sessions retain the MCP tool list cached before patching).
2. Run `claudeforge diagnose` (and `claudeforge --app-path "<path>" diagnose` for nested Magpie bundles) to confirm patch gates, target signature, and actual running bundle path.
3. Ask Claude to take a real screenshot of your desktop (Computer Use) or open an external URL in the Browser pane (Browser Use).
