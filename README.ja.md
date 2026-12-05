# ClaudeForge

<p align="center">
  <strong>クロスプラットフォーム対応 Claude Desktop 公式ビルド取得・展開・3P 機能アンロックツール（macOS &amp; Windows）</strong>
</p>

<p align="center">
  <img alt="Platform" src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-1C1917?style=flat-square" />
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024%20Edition-D97757?style=flat-square" />
  <img alt="UI" src="https://img.shields.io/badge/UI-longbridge%2Fnsh%200.6.1-57534E?style=flat-square" />
  <img alt="Recipe" src="https://img.shields.io/badge/recipes-2026.12.04--v6-047857?style=flat-square" />
  <img alt="License" src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" />
</p>

<p align="center">
  <a href="README.md">English</a> | <a href="README.zh-CN.md">简体中文</a> | <b>日本語</b>
</p>

---

**ClaudeForge** は、**Rust + [longbridge/nsh](https://github.com/longbridge/nsh)** で構築された軽量デスクトップツール兼 CLI です。サードパーティ API 中継・独自 Gateway（`3p` / `custom-3p`）環境向けに、公式インストーラー取得、バージョン別バックアップ、`app.asar` の冪等パッチおよび署名ハッシュ更新を自動化し、**Computer Use** と **Browser Use** をローカルで有効化します。

---

## 主な機能

- **マルチチャンネル取得 & バージョン指定ビルド**：`Latest` / `Stable` / `Staggered` と Windows 過去版（`winget-pkgs`）を取得し、任意のバージョンを構築可能。
- **純 Rust 製・冪等 ASAR エンジン**：Node.js/Electron 不要。バージョン別バックアップから再構築するため冪等性があり、ワンクリックで復元できます。
- **Computer Use & Browser Use 有効化**：静的フラグ、`18.x` MDM 制限バイパス、`builtinBrowserHostPolicy` 解除、`chicagoEnabled` 既定有効化に対応。
- **Windows ルーズ MSIX 耐障害デプロイ**：`%40ant` OPC パス修復、`CoworkVMService` ロック回避、`claude.exe` ハッシュ更新を自動実行。
- **UI 言語ロック & 定期チェック**：パッケージ内宣言ロケール（`en-US`、`ja-JP` 等）を固定し、再起動後の巻き戻りを防止します。

---

## クイックスタート

### 1. リリース版の入手
[GitHub Releases](../../releases) からダウンロードしてください：
- **Windows**：`ClaudeForge-Setup-windows-x64.exe`（単一インストーラー）、`ClaudeForge-windows-x64.zip`（ポータブル）、`claudeforge-windows-x64.exe`（単一 CLI）。
- **macOS**：`ClaudeForge-macos.zip`（`ClaudeForge.app`）、`claudeforge-macos`（単一 CLI）。

### 2. GUI / CLI の基本操作
```bash
claudeforge diagnose                   # 環境・パッチ・ログ診断
claudeforge releases                   # 公式チャンネル & 過去バージョン一覧
claudeforge build --fetch-official     # 最新 Stable を取得して構築
claudeforge build --version 18.44023.0 # 指定バージョンを取得して構築
claudeforge verify                     # main.log の有効化状態を確認
```

---

## ドキュメント

- [アーキテクチャ・3P 機能境界・パッチレシピ一覧（English）](docs/architecture.md) / [簡体字中国語](docs/zh-CN/architecture.md)
- [CLI リファレンス・ローカル開発・GitHub Actions（English）](docs/cli-and-dev.md) / [簡体字中国語](docs/zh-CN/cli-and-dev.md)
- [よくある質問 FAQ（English）](docs/faq.md) / [簡体字中国語](docs/zh-CN/faq.md)

---

## 免責事項 & ライセンス

- 正当に入手したソフトウェアのローカル互換性検証およびバージョン管理を目的としています。Anthropic PBC とは無関係です。
- [MIT License](LICENSE) のもとで公開されています。
