# 架构原理、3P 能力边界与补丁配方

[English](../architecture.md) | **简体中文** | [返回 README](../../README.zh-CN.md)

---

## 构建与修补流水线

```mermaid
flowchart LR
    A["官方通道 / Winget / 本地包"] -->|"64KB 流式校验下载"| B["原版备份库 (按版本隔离)"]
    B -->|"读取原版 app.asar"| C["Rust ASAR 解析与配方引擎 (P1-P12)"]
    C -->|"字节替换 + 区块/Header SHA-256 重算"| D["落盘并全条目二次复验"]
    D -->|"Windows: 更新 claude.exe 哈希 / OPC 修复<br/>macOS: 更新 Info.plist + codesign"| E["写入语言锁定配置并重启 Claude"]
    E -->|"日志验收"| F["verify: chicago enabled=true"]
```

### 幂等重建机制
1. 每个版本（如 `18.35363.2.0`、`18.44023.0`）都会在备份目录（Windows 为 `%LOCALAPPDATA%\ClaudeForge\backups\<version>`，macOS 为 `~/Library/Application Support/ClaudeForge/backups/<version>`）单独保存未修改的原版 `app.asar` 与主程序。
2. 每次执行 `build` 都会先恢复原版，再在内存中使用 [default-recipes.json](../../recipes/default-recipes.json)（`SIMD memmem` 锚点窗口加速）打补丁，随后做 JS 语法词法自检与全量 SHA-256 重算复验。
3. **macOS 签名与 TCC 说明**：重签（如由 Anthropic 官方 `Q6L2SF6YDW` 变为 `adhoc`）会导致系统辅助功能 `csreq` 签名条件失效，官方旧授权无法自动继承；详见 [FAQ](faq.md)。

---

## 3P / 第三方中转站能力边界

在纯 `3p / custom-3p`（第三方 API 中转站 / 自建 Gateway）模式下，Claude Desktop 各项能力边界如下：

| 类别 | 具体能力 | 说明 |
| :--- | :--- | :--- |
| **ClaudeForge 解锁并恢复** | **In-App Computer Use**（`mcp__computer-use__*`）、**In-App Browser Use**（内置浏览器窗格）、**界面语言锁定**、**原生沙盒/窗口模块（`@ant/claude-native`）** | 通过 `P1`–`P12` 补丁、OPC `%40` → `@` 路径修复与预启动语言锁恢复。 |
| **原生已可用** | 本地 **Code / Cowork 会话**、本地文件与终端执行、**Direct MCP Servers**（如 `chrome-devtools-mcp` / Playwright MCP）、本地 **Skills / Plugins**、本地定时任务（`CCDScheduledTasks`）、`/v1/models` 模型发现 | 无需额外补丁即可使用；`WebFetch` 确认提示与 Git `third_party` 隔离为正常客户端安全策略。 |
| **需 Anthropic 第一方云端后端（客户端单端补丁无法绕过）** | **Remote Control（网页/手机远程接管）**、**官方 `claude-in-chrome` 浏览器扩展桥接**、云端对话同步/账号共享库、**官方语音转文字流**（`voice_stream`）、远程 GrowthBook 动态灰度 | 硬依赖 Anthropic 托管后端；其中 `claude-in-chrome` 在 1p 下依赖 `wss://bridge.claudeusercontent.com`，在 3p 本地管道下要求桌面端与 Chrome 商店扩展**双方**持有 `api.anthropic.com` 签发的 `localPairing` 组织证书。 |

---

## 补丁配方一览（`recipes/default-recipes.json`）

当前默认配方版本：**`2026.12.04-v6`**

| 规则 ID | 作用范围 | 必需 | 说明 |
| :--- | :--- | :---: | :--- |
| `P1_static_table` | CU & BU | 是 | 向静态特性表注入 `4293378213` / `36693946` / `40173473` / `1291166712`（`chicago_config`）及 `18.x` 门控（`2486083521` / `2461748452` / `3957786596` / `384090781`） |
| `P2_selector` | BU | 是 | 恒真化内置浏览器选择器（兼容 `legacy` 与 `selfHostedSessions`） |
| `P3_renderer_bootstrap` | CU & BU | 是 | 渲染层 GrowthBook 默认表开启 `745998442` 与 `709117870` |
| `P4_build_config` | BU | 是 | `rendererConfig` / `buildConfig` 中的 `builtinBrowserEnabled` 置为 `!0` |
| `P5_dramatic_shrimp` | BU | 是 | Cowork 组织开关 `dramatic_shrimp` 置为 `"available"` |
| `P6_cowork_browser_available` | BU | 是 | 恒真化 `isCoworkBrowserAvailable` 绕过 fail-closed |
| `P7_chicago_device_management` | CU (18.x) | 否 | 绕过 `18.x` 设备管理（MDM）限制门控（`allowedByDeviceManagement=true`） |
| `P8_locale_bootstrap` | Locale Lock | 否 | 启动前读取 `claudeforge-locale.txt` 注入命令行语言开关与主配置 |
| `P9_locale_guard` | Locale Lock | 否 | 拦截渲染层启动后的语言重置请求 |
| `P10_browser_host_policy` | BU (18.x) | 否 | 解除 `18.x` 3p 模式 `builtinBrowserHostPolicy()` 域访问封锁 |
| `P11_browser_enabled_method` | BU (18.x) | 否 | 恒真化 3p `builtinBrowserEnabled()` 服务端判定 |
| `P12_chicago_default_enabled` | CU (18.x) | 否 | 将默认偏好 `chicagoEnabled` 置为 `!0`（仍支持用户在设置页手动关闭） |

> 注：`P7`–`P12` 均标记为 `"required": false`，确保旧版本 Claude Desktop（`1.49585.0`、`2.7032.0.0`、`4.16336.0.0`、`6.x`）依然完全兼容。
