# CLI 命令、本地开发与 CI/CD

[English](../cli-and-dev.md) | **简体中文** | [返回 README](../../README.zh-CN.md)

---

## CLI 完整命令参考

所有命令均支持全局 `--json` 参数输出结构化 JSON。

```bash
# 环境诊断（检查安装路径、目标签名、实际运行副本、补丁状态与日志验收；支持 --app-path 指定 Magpie 内嵌副本）
claudeforge diagnose
claudeforge --app-path "/Applications/Claude Magpie.app/Contents/Helpers/Claude.app" diagnose

# 检查官网最新版本 / 拉取官网多通道与历史版本目录
claudeforge check
claudeforge releases

# 执行一键构建与打补丁
claudeforge build                        # 基于本机已安装/原版备份幂等重打补丁
claudeforge build --fetch-official       # 下载官网最新版本并部署构建
claudeforge build --version 18.44023.0   # 下载并构建指定官方版本
claudeforge build --package path/to.msix # 基于本地 .msix / .zip / .dmg 构建
claudeforge build --patch-only --no-launch

# 只读预演 / 回滚 / 日志验收 / 备份与配方查询 / 语言设置 / 后台守护
claudeforge dry-run --asar "C:\Users\<你>\AppData\Local\ClaudeDesktop\app\resources\app.asar"
claudeforge restore
claudeforge restore --version 18.35363.2.0
claudeforge verify
claudeforge backups
claudeforge recipes
claudeforge locale
claudeforge locale --set en-US
claudeforge locale --set ""
claudeforge daemon --now
```

---

## 本地开发与打包

### 环境要求

- **Rust Toolchain**：`stable`（Edition 2024）
  - Windows：需安装 Visual Studio Build Tools（Desktop development with C++）
  - macOS：需安装 Xcode Command Line Tools
- **NSH CLI**（`0.8.1+`）：
  ```bash
  # macOS / Linux
  curl -fsSL https://nsh.dev/install.sh | sh
  # Windows (PowerShell)
  irm https://nsh.dev/install.ps1 | iex
  ```
- *可选*（本地生成单文件 Windows 安装向导）：[Inno Setup 6](https://jrsoftware.org/isinfo.php)（`winget install JRSoftware.InnoSetup`）

### 常用开发与验证命令

```bash
# 运行 Rust 核心库与 CLI 单元测试
cargo test -p claudeforge-core -p claudeforge-cli

# 类型检查与 NSH 无头 UI 测试
nsh check
nsh test

# 启动桌面端开发运行
nsh run

# 构建体积优化版 Windows 发布包（输出至 dist/）
powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1
```

---

## GitHub Actions CI/CD 流水线

- **`.github/workflows/ci.yml`**：在 `push`（`main` / `master`）及 `pull_request` 时自动在 Linux / macOS / Windows 上执行 `cargo test`、`nsh check` 与 `nsh test`。
- **`.github/workflows/release.yml`**：推送 `v*` 标签（例如 `git tag v1.0.0 && git push origin v1.0.0`）或手动 `workflow_dispatch` 触发后，自动构建 macOS（`.app` ZIP + CLI + `SHA256SUMS`）与 Windows x64（便携 ZIP + Inno Setup 单文件安装器 + CLI + `SHA256SUMS`）双平台产物，并自动创建 GitHub Release。

---

## 项目目录结构

```text
claudeforge/
├── .github/workflows/          # CI 测试与双平台自动发布流水线
├── assets/                     # 应用图标资源
├── crates/
│   ├── claudeforge-core/       # ASAR 解析重算、配方引擎、发布探测、平台适配、后台调度
│   └── claudeforge-cli/        # CLI 命令行入口
├── docs/                       # 架构、CLI、CI/CD 与 FAQ 文档
├── recipes/                    # 外置补丁配方清单 (default-recipes.json)
├── scripts/                    # Windows 体积优化打包脚本
├── src/                        # NSH Rust 原生桥接模块 (ForgeBridge)
├── App.tsx                     # 紧凑暖色工艺风桌面端 UI
├── App.test.tsx                # NSH 无头 UI 自动化测试
├── Cargo.toml                  # Cargo Workspace 配置
├── LICENSE                     # MIT 协议
└── nsh.json                    # NSH 应用清单
```
