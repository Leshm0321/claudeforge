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

### 5. 验收 Computer Use / Browser Use 需要注意什么？

1. 构建并自动重启 Claude Desktop 后，**请务必新建一个 Code 或 Cowork 对话**（旧对话会沿用补丁前缓存的 MCP 工具列表）。
2. 可执行 `claudeforge verify` 确认日志输出 `chicago enabled=true`。
3. 尝试让 Claude 截取桌面（验证 Computer Use）或在内置浏览器打开外部网页（验证 Browser Use）。
