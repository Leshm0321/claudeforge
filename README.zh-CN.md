# ClaudeForge

<p align="center">
  <strong>跨平台 Claude Desktop 官方版本拉取、解包部署与 3P 能力解锁构建工具（macOS &amp; Windows）</strong>
</p>

<p align="center">
  <img alt="Platform" src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-1C1917?style=flat-square" />
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024%20Edition-D97757?style=flat-square" />
  <img alt="UI" src="https://img.shields.io/badge/UI-longbridge%2Fnsh%200.6.1-57534E?style=flat-square" />
  <img alt="Recipe" src="https://img.shields.io/badge/recipes-2026.12.04--v6-047857?style=flat-square" />
  <img alt="License" src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" />
</p>

<p align="center">
  <a href="README.md">English</a> | <b>简体中文</b> | <a href="README.ja.md">日本語</a>
</p>

---

**ClaudeForge** 是一款基于 **Rust + [longbridge/nsh](https://github.com/longbridge/nsh)** 的轻量级桌面工具与 CLI，专为使用第三方 API 中转站 / 自建 Gateway（`3p` / `custom-3p` 模式）的 Claude Desktop 用户打造。它支持拉取官方多通道与历史版本、按版本保存原版备份，并在纯 Rust 内存引擎中幂等修补 `app.asar` 与签名哈希，恢复本地 **Computer Use** 与 **Browser Use**。

---

## 核心特性

- **官网多通道 & 指定版本构建**：支持实时获取 `Latest` / `Stable` / `Staggered` 通道及 Windows 历史归档版本（`winget-pkgs`），任选版本下载构建。
- **纯 Rust 幂等 ASAR 引擎**：零 Node.js/Electron 依赖，始终基于原版备份重建，兼容 `1.x` 至最新 `18.35363.2+` 并支持一键无损回滚。
- **Computer Use & Browser Use 全解锁**：解锁静态特征开关、绕过 `18.x` MDM 限制、解除 `builtinBrowserHostPolicy` 封锁并默认启用 `chicagoEnabled`。
- **Windows 松散 MSIX 容错部署**：自动修复 `%40ant` OPC 编码路径、无感处理 `CoworkVMService` 系统文件锁、更新 `claude.exe` 完整性哈希。
- **声明语言锁定 & 定时巡检**：支持将界面锁定为安装包声明的任意语言（如 `en-US`、`ja-JP`），并提供后台定时检查守护线程。

---

## 快速开始

### 1. 下载预编译发行包
前往 [GitHub Releases](../../releases)：
- **Windows**：`ClaudeForge-Setup-windows-x64.exe`（单文件安装器）、`ClaudeForge-windows-x64.zip`（便携包）或 `claudeforge-windows-x64.exe`（独立 CLI）。
- **macOS**：`ClaudeForge-macos.zip`（`ClaudeForge.app`）或 `claudeforge-macos`（独立 CLI）。

### 2. 桌面端操作
1. 点击 **「拉取版本列表」** 选择指定版本并 **「构建所选版本」**，或直接点击 **「手动构建（本地）」** / **「从官网获取并构建」**。
2. 在 **「Claude 界面语言」** 中点击目标语言并重启 Claude Desktop 即可持久锁定。
3. 需要还原时点击 **「一键回滚原版」**。

### 3. CLI 常用命令
```bash
claudeforge diagnose                   # 检查安装、权限、补丁状态与日志验收
claudeforge releases                   # 拉取官网实时通道与历史版本列表
claudeforge build --fetch-official     # 拉取官网最新稳定版并自动构建
claudeforge build --version 18.44023.0 # 下载并构建指定官方版本
claudeforge verify                     # 验证日志中的 chicago enabled=true 状态
```

---

## 详细文档

- [架构原理、3P 能力边界与补丁配方（`P1`–`P12`）](docs/zh-CN/architecture.md)
- [CLI 完整参数、本地开发与 GitHub Actions CI/CD](docs/zh-CN/cli-and-dev.md)
- [常见问题解答（FAQ）](docs/zh-CN/faq.md)

---

## 免责声明与协议

- 仅限用于合法授权软件的本地兼容性适配与版本管理研究；本项目与 Anthropic PBC 无关。
- 以 [MIT License](LICENSE) 开源。
