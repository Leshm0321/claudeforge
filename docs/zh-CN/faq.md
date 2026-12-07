# 常见问题（FAQ）

[English](../faq.md) | **简体中文** | [返回 README](../../README.zh-CN.md)

---

### 1. 为什么 Windows 便携包目录下除了 `ClaudeForge.exe` 还有一个 `nsh/` 文件夹？

`ClaudeForge` 使用 `longbridge/nsh` 框架构建：
- **macOS**：所有内容封装在标准的单个 `ClaudeForge.app` 应用包（`Contents/Resources/`）中。
- **Windows 便携包**：`nsh package` 会将 Rust 原生宿主编译为 `ClaudeForge.exe`，把编译后的前端 TSX 字节码（`bundle.nshc`）、`app.json` 与图标放进同级 `nsh/` 目录（共约 170 KB）。启动时 `ClaudeForge.exe` 会加载同目录的 `nsh/bundle.nshc`，因此便携目录中二者需放在一起。

如果希望 Windows 上是**单个 `.exe` 安装体验**：
- 请从 GitHub Releases 下载 **`ClaudeForge-Setup-windows-x64.exe`**（由 CI 调用 Inno Setup 编译 `dist/ClaudeForge.iss` 生成）。
- 命令行版本 **`claudeforge-windows-x64.exe`** 本身始终是无外部目录依赖的纯单文件 `.exe`。

---

### 2. 能否通过打补丁开启官方 `claude-in-chrome` 浏览器扩展？

**不能仅靠给桌面客户端打补丁实现。** 基于 `index.chunk-DY4kCHeu.js`（`$Un()`、`xao()`、`Ioo()`、`usesHostedChromeBridge()`）的源码分析：
- `1p` 模式依赖官方云端中继 `wss://bridge.claudeusercontent.com`。
- `3p` 本地命名管道模式（`chrome-native-host.exe`）中，桌面端与 Chrome Web Store 官方扩展**双方**均强制校验由 `api.anthropic.com` 控制面签发的 `localPairing` 组织身份证书（绑定 `orgUuid`）。

即便绕过桌面端校验，Chrome 扩展端仍要求登录官方 `claude.ai` 并拒绝未签发配对证书的桌面端。  
**推荐替代方案**：
- 应用内网页任务直接使用已解锁的 **Browser Use**。
- 需要控制本机外部真实 Chrome 浏览器时，建议直接在设置里接入开源 MCP（如 **`chrome-devtools-mcp`**、**Playwright MCP** 或 **`browsermcp`**）。

---

### 3. Windows 首次部署为什么会弹出 UAC 提权并要求开启开发者模式？

为了在修改 `app.asar` 后仍能以官方 UWP/MSIX 应用身份启动，Windows 需要开启 `AllowDevelopmentWithoutDevLicense` 并将解压目录注册为松散布局（`Add-AppxPackage -Register`）。仅在首次注册或切换版本时需要 UAC 提权；同版本重打补丁与语言切换完全在用户目录免提权完成。

---

### 4. 为什么本机 `cowork-svc.exe` 被占用时也能正常完成构建？

Claude Desktop 在 Windows 上会运行后台系统服务 `CoworkVMService`（`NT AUTHORITY\SYSTEM`），并锁定 `app/resources/cowork-svc.exe`（Windows `ERROR_ACCESS_DENIED` / `os error 5`）。ClaudeForge 在清理与写入时：
- 若目标文件字节内容与新包一致，自动跳过覆盖；
- 若跨版本更新导致内容变化，通过 NTFS 同盘原子重命名（`*.cfold.<pid>`）让位写入，无需手动停服务或重启。

---

### 5. macOS 系统设置里“辅助功能”开关已打开，为什么 Computer Use 仍报 `Accessibility permission(s) are still not granted`？

macOS 隐私授权（TCC）除了记录开关与 Bundle ID（`com.anthropic.claudefordesktop`），还会绑定代码签名条件（`csreq`）。官方版由 Anthropic Developer ID 签名（`TeamIdentifier=Q6L2SF6YDW`），而默认重签使用 ad-hoc 签名（`Signature=adhoc`、`TeamIdentifier=not set`）。**官方签名版的允许记录无法沿用给重签后的进程。**

**通过 macOS 正常授权流程恢复的步骤（无需修改 TCC.db，也无需 `tccutil reset`）：**
1. **完全退出** Claude 及宿主启动器（如 **Claude Magpie**）。
2. 打开 **系统设置 → 隐私与安全性 → 辅助功能**。
3. 选中列表中已有的 **`Claude`**，点击 **`−`** **彻底移除旧条目**（仅反复开关旧条目无法更新底层 `csreq` 条件）。
4. 点击 **`+`** 添加**实际运行的那一份 `.app` 包**（可用 `claudeforge diagnose` 核对实际运行路径）：
   - 普通安装：选择 `/Applications/Claude.app`；
   - Claude Magpie 启动的内嵌副本：在选文件弹窗按 **`⌘⇧G`**，输入 `/Applications/Claude Magpie.app/Contents/Helpers/Claude.app`（按本机 Magpie 实际路径调整）并添加。
5. 确认开关处于打开状态，重新启动 Claude / Magpie，在会话内**实际请求一次 Computer Use 桌面截图**确认可生成截图（不要只看 `chicago enabled=true` 日志）。

**局限与再次打补丁说明：**
- 使用默认 ad-hoc（`-`）重签时，每次重打补丁都会产生新的 `CDHash`，因此后续更新版本或再次重签通常需要重复第 1–5 步重新添加授权。
- 若在 `~/Library/Application Support/ClaudeForge/config.json` 中配置稳定的本地代码签名证书（`macosSignIdentity`），虽同样无法继承 Anthropic 官方的旧授权（首次仍需移除旧条目并重加一次），但保持证书链不变可减少再次补丁后 `CDHash` 失效的概率（需以实际截图复测为准）。

---

### 6. 验收 Computer Use / Browser Use 需要注意什么？

1. 构建并自动重启 Claude Desktop 后，**请务必新建一个 Code 或 Cowork 对话**（旧对话会沿用补丁前缓存的 MCP 工具列表）。
2. 运行 `claudeforge diagnose`（若使用 Magpie 内嵌副本可加 `--app-path "/Applications/Claude Magpie.app/Contents/Helpers/Claude.app"`）分别核对「补丁门控生效」「目标签名身份」和「实际运行副本」，注意系统隐私授权始终以实测截图为准。
3. 在新对话中让 Claude 实际截取桌面（验证 Computer Use）或在内置浏览器打开外部网页（验证 Browser Use）。
