//! Native Rust bridge exported to `App.tsx` as `claudeforge/native`.

use claudeforge_core::{
    AutoPolicy, BuildOptions, ForgeConfig, ForgeService, OfficialReleaseInfo, ReleaseCatalogItem,
    SchedulerDaemon,
};
use nsh_core::prelude::*;
use serde::Serialize;
use serde_json::json;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

#[native_module("claudeforge/native")]
fn native(registry: &mut Registry) {
    registry.module::<ForgeBridge>();
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct JobSnapshot {
    running: bool,
    kind: String,
    success: Option<bool>,
    summary: String,
    error: Option<String>,
    latest_release: Option<OfficialReleaseInfo>,
    release_catalog: Vec<ReleaseCatalogItem>,
    logs: Vec<String>,
}

impl Default for JobSnapshot {
    fn default() -> Self {
        Self {
            running: false,
            kind: "idle".into(),
            success: None,
            summary: String::new(),
            error: None,
            latest_release: None,
            release_catalog: Vec::new(),
            logs: Vec::new(),
        }
    }
}

struct JobRunner {
    state: Arc<Mutex<JobSnapshot>>,
}

impl JobRunner {
    fn global() -> &'static Self {
        static INSTANCE: OnceLock<JobRunner> = OnceLock::new();
        INSTANCE.get_or_init(|| Self {
            state: Arc::new(Mutex::new(JobSnapshot::default())),
        })
    }

    fn snapshot(&self) -> JobSnapshot {
        self.state.lock().unwrap().clone()
    }

    fn push_log(state: &Arc<Mutex<JobSnapshot>>, line: &str) {
        let mut g = state.lock().unwrap();
        if line.starts_with("正在下载安装包:")
            && let Some(last) = g.logs.last_mut()
            && last.starts_with("正在下载安装包:")
        {
            *last = line.to_owned();
            g.summary = line.to_owned();
            return;
        }
        g.logs.push(line.to_owned());
        if g.logs.len() > 80 {
            let drain = g.logs.len() - 80;
            g.logs.drain(0..drain);
        }
        g.summary = line.to_owned();
    }

    fn try_begin(&self, kind: &str, initial_log: &str) -> Option<Arc<Mutex<JobSnapshot>>> {
        let mut g = self.state.lock().unwrap();
        if g.running {
            return None;
        }
        g.running = true;
        g.kind = kind.to_owned();
        g.success = None;
        g.error = None;
        g.summary = initial_log.to_owned();
        g.logs = vec![initial_log.to_owned()];
        Some(Arc::clone(&self.state))
    }
}

/// Native bridge exposing `claudeforge-core` operations to the NSH TSX UI.
#[module]
pub struct ForgeBridge;

#[module]
impl ForgeBridge {
    /// Diagnose the local Claude Desktop environment and return JSON.
    pub fn diagnose_json() -> String {
        match ForgeService::load() {
            Ok(svc) => serde_json::to_string(&svc.diagnose())
                .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string()),
            Err(e) => json!({ "error": e.to_string() }).to_string(),
        }
    }

    /// Check official Anthropic channels synchronously and return JSON.
    pub fn check_latest_json() -> String {
        match ForgeService::load().and_then(|mut svc| svc.check_latest_official()) {
            Ok(rel) => serde_json::to_string(&rel)
                .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string()),
            Err(e) => json!({ "error": e.to_string() }).to_string(),
        }
    }

    /// Start an async official release check on a background thread.
    pub fn start_check_json() -> String {
        let runner = JobRunner::global();
        let Some(state) = runner.try_begin("check", "==> 检查 Anthropic 官方发布通道...") else {
            return serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into());
        };
        thread::spawn(move || {
            let res = ForgeService::load().and_then(|mut svc| svc.check_latest_official());
            let mut g = state.lock().unwrap();
            g.running = false;
            match res {
                Ok(rel) => {
                    let msg = format!("✓ 官网最新版本: {} ({})", rel.version, rel.filename);
                    g.success = Some(true);
                    g.summary = format!("官网最新版本: {} ({})", rel.version, rel.filename);
                    g.logs.push(msg);
                    g.logs.push(format!("  URL: {}", rel.download_url));
                    g.latest_release = Some(rel);
                }
                Err(e) => {
                    let err = e.to_string();
                    g.success = Some(false);
                    g.summary = format!("检查失败: {err}");
                    g.error = Some(err.clone());
                    g.logs.push(format!("ERROR: {err}"));
                }
            }
        });
        serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into())
    }

    /// Start an async official release catalog fetch (`Latest`/`Stable`/`Staggered` + archive).
    pub fn start_list_releases_json() -> String {
        let runner = JobRunner::global();
        let Some(state) = runner.try_begin("releases", "==> 正在从官网拉取版本列表...") else {
            return serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into());
        };
        thread::spawn(move || {
            let res = ForgeService::load().and_then(|svc| svc.list_official_releases());
            let mut g = state.lock().unwrap();
            g.running = false;
            match res {
                Ok(list) => {
                    let live_count = list.iter().filter(|x| x.channel != "archive").count();
                    for item in list.iter().filter(|x| x.channel != "archive") {
                        g.logs.push(format!(
                            "  • [{}] {} ({})",
                            item.channel_label,
                            item.version,
                            item.pub_date.as_deref().unwrap_or("-")
                        ));
                    }
                    let summary = format!(
                        "已获取 {} 个官方版本（{} 个实时通道，选择任意版本即可构建）",
                        list.len(),
                        live_count
                    );
                    g.logs.push(format!("✓ {summary}"));
                    if let Some(first) = list.first()
                        && let Some(url) = &first.download_url
                    {
                        g.latest_release = Some(OfficialReleaseInfo {
                            platform: std::env::consts::OS.to_owned(),
                            arch: std::env::consts::ARCH.to_owned(),
                            version: first.version.clone(),
                            download_url: url.clone(),
                            filename: first
                                .filename
                                .clone()
                                .unwrap_or_else(|| "Claude-installer".into()),
                            sha256: first.sha256.clone(),
                            source: first.source.clone(),
                        });
                    }
                    g.release_catalog = list;
                    g.success = Some(true);
                    g.summary = summary;
                }
                Err(e) => {
                    let err = e.to_string();
                    g.success = Some(false);
                    g.summary = format!("拉取版本列表失败: {err}");
                    g.error = Some(err.clone());
                    g.logs.push(format!("ERROR: {err}"));
                }
            }
        });
        serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into())
    }

    /// Start an async build & patch pipeline for an explicit official version.
    pub fn start_build_version_json(target_version: String, no_launch: bool) -> String {
        let ver = target_version.trim().to_owned();
        if ver.is_empty() {
            return Self::start_build_json(true, String::new(), false, no_launch);
        }
        let runner = JobRunner::global();
        let initial = format!("==> 启动指定版本构建流水线 ({ver})");
        let Some(state) = runner.try_begin("build", &initial) else {
            return serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into());
        };
        let opts = BuildOptions {
            fetch_official: true,
            target_version: Some(ver),
            local_package: None,
            patch_only: false,
            no_launch,
        };
        thread::spawn(move || {
            let state_for_emit = Arc::clone(&state);
            let res = ForgeService::load().and_then(|mut svc| {
                svc.run_build_with_progress(&opts, |line| {
                    JobRunner::push_log(&state_for_emit, &format!("  {line}"));
                })
            });
            let mut g = state.lock().unwrap();
            g.running = false;
            match res {
                Ok(rep) => {
                    let summary = format!(
                        "构建完成 [{}] 版本 {}（校验 {} 条目）",
                        rep.status, rep.version, rep.verified_entries
                    );
                    g.success = Some(true);
                    g.summary = summary.clone();
                    g.logs.push(format!("✓ {summary}"));
                }
                Err(e) => {
                    let err = e.to_string();
                    g.success = Some(false);
                    g.summary = format!("构建中止: {err}");
                    g.error = Some(err.clone());
                    g.logs.push(format!("ERROR: {err}"));
                }
            }
        });
        serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into())
    }

    /// Start an async build & patch pipeline on a background thread.
    pub fn start_build_json(
        fetch_official: bool,
        local_package: String,
        patch_only: bool,
        no_launch: bool,
    ) -> String {
        let runner = JobRunner::global();
        let initial = if fetch_official {
            "==> 启动官网拉取 + 自动构建流水线"
        } else {
            "==> 启动本地幂等构建流水线"
        };
        let Some(state) = runner.try_begin("build", initial) else {
            return serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into());
        };
        let opts = BuildOptions {
            fetch_official,
            target_version: None,
            local_package: if local_package.trim().is_empty() {
                None
            } else {
                Some(local_package)
            },
            patch_only,
            no_launch,
        };
        thread::spawn(move || {
            let state_for_emit = Arc::clone(&state);
            let res = ForgeService::load().and_then(|mut svc| {
                svc.run_build_with_progress(&opts, |line| {
                    JobRunner::push_log(&state_for_emit, &format!("  {line}"));
                })
            });
            let mut g = state.lock().unwrap();
            g.running = false;
            match res {
                Ok(rep) => {
                    let summary = format!(
                        "构建完成 [{}] 版本 {}（校验 {} 条目）",
                        rep.status, rep.version, rep.verified_entries
                    );
                    g.success = Some(true);
                    g.summary = summary.clone();
                    g.logs.push(format!("✓ {summary}"));
                }
                Err(e) => {
                    let err = e.to_string();
                    g.success = Some(false);
                    g.summary = format!("构建中止: {err}");
                    g.error = Some(err.clone());
                    g.logs.push(format!("ERROR: {err}"));
                }
            }
        });
        serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into())
    }

    /// Start an async rollback from pristine backup on a background thread.
    pub fn start_restore_json(version: String) -> String {
        let runner = JobRunner::global();
        let initial = format!(
            "==> 执行回滚 {}",
            if version.trim().is_empty() {
                "(当前版本)"
            } else {
                version.as_str()
            }
        );
        let Some(state) = runner.try_begin("restore", &initial) else {
            return serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into());
        };
        thread::spawn(move || {
            let v = if version.trim().is_empty() {
                None
            } else {
                Some(version.as_str())
            };
            let res = ForgeService::load().and_then(|svc| svc.run_restore(v));
            let mut g = state.lock().unwrap();
            g.running = false;
            match res {
                Ok(rep) => {
                    for l in rep.logs {
                        g.logs.push(format!("  {l}"));
                    }
                    let summary = format!("已回滚至原版（版本 {}）", rep.version);
                    g.success = Some(true);
                    g.summary = summary.clone();
                    g.logs.push(format!("✓ {summary}"));
                }
                Err(e) => {
                    let err = e.to_string();
                    g.success = Some(false);
                    g.summary = format!("回滚失败: {err}");
                    g.error = Some(err.clone());
                    g.logs.push(format!("ERROR: {err}"));
                }
            }
        });
        serde_json::to_string(&runner.snapshot()).unwrap_or_else(|_| "{}".into())
    }

    /// Poll the current background job progress & streamed logs as JSON.
    pub fn job_status_json() -> String {
        serde_json::to_string(&JobRunner::global().snapshot())
            .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string())
    }

    /// Execute the build & patch pipeline synchronously and return a JSON report.
    pub fn run_build_json(
        fetch_official: bool,
        local_package: String,
        patch_only: bool,
        no_launch: bool,
    ) -> String {
        let opts = BuildOptions {
            fetch_official,
            target_version: None,
            local_package: if local_package.trim().is_empty() {
                None
            } else {
                Some(local_package)
            },
            patch_only,
            no_launch,
        };
        match ForgeService::load().and_then(|mut svc| svc.run_build(&opts)) {
            Ok(rep) => serde_json::to_string(&rep)
                .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string()),
            Err(e) => json!({ "success": false, "error": e.to_string() }).to_string(),
        }
    }

    /// Restore the original backup for `version` synchronously.
    pub fn run_restore_json(version: String) -> String {
        let v = if version.trim().is_empty() {
            None
        } else {
            Some(version.as_str())
        };
        match ForgeService::load().and_then(|svc| svc.run_restore(v)) {
            Ok(rep) => serde_json::to_string(&rep)
                .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string()),
            Err(e) => json!({ "success": false, "error": e.to_string() }).to_string(),
        }
    }

    /// Return the saved backup inventory as JSON array.
    pub fn list_backups_json() -> String {
        match ForgeService::load().and_then(|svc| svc.list_backups()) {
            Ok(list) => serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()),
            Err(_) => "[]".into(),
        }
    }

    /// Return the embedded recipe manifest as JSON.
    pub fn recipe_json() -> String {
        match ForgeService::load() {
            Ok(svc) => serde_json::to_string(&svc.recipe).unwrap_or_else(|_| "{}".into()),
            Err(_) => "{}".into(),
        }
    }

    /// Return the persisted scheduler/app configuration as JSON.
    pub fn get_config_json() -> String {
        match ForgeConfig::load() {
            Ok(cfg) => serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".into()),
            Err(_) => "{}".into(),
        }
    }

    /// Save scheduler & proxy configuration and return the updated JSON.
    pub fn save_config_json(
        schedule_enabled: bool,
        check_interval_hours: u32,
        policy: String,
        proxy_url: String,
    ) -> String {
        let mut cfg = ForgeConfig::load().unwrap_or_default();
        cfg.schedule_enabled = schedule_enabled;
        cfg.check_interval_hours = check_interval_hours.max(1);
        cfg.auto_policy = match policy.as_str() {
            "download_only" => AutoPolicy::DownloadOnly,
            "auto_build" => AutoPolicy::AutoBuild,
            _ => AutoPolicy::NotifyOnly,
        };
        cfg.proxy_url = if proxy_url.trim().is_empty() {
            None
        } else {
            Some(proxy_url.trim().to_owned())
        };
        match cfg.save() {
            Ok(()) => serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".into()),
            Err(e) => json!({ "error": e.to_string() }).to_string(),
        }
    }

    /// Verify Claude Desktop main.log and return JSON.
    pub fn verify_logs_json() -> String {
        match ForgeService::load() {
            Ok(svc) => serde_json::to_string(&svc.verify_logs())
                .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string()),
            Err(e) => json!({ "error": e.to_string() }).to_string(),
        }
    }

    /// Start the background polling daemon thread and return its snapshot JSON.
    pub fn scheduler_start_json() -> String {
        serde_json::to_string(&SchedulerDaemon::global().start())
            .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string())
    }

    /// Stop the background polling daemon thread and return its snapshot JSON.
    pub fn scheduler_stop_json() -> String {
        serde_json::to_string(&SchedulerDaemon::global().stop())
            .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string())
    }

    /// Trigger an immediate background check cycle and return its snapshot JSON.
    pub fn scheduler_trigger_json() -> String {
        serde_json::to_string(&SchedulerDaemon::global().trigger_now())
            .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string())
    }

    /// Read current background scheduler status & recent events as JSON.
    pub fn scheduler_status_json() -> String {
        serde_json::to_string(&SchedulerDaemon::global().snapshot())
            .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string())
    }

    /// Persist Claude Desktop interface locale and write it to Claude config.json files.
    pub fn set_claude_locale_json(locale: String) -> String {
        let target = if locale.trim().is_empty() {
            None
        } else {
            Some(locale.trim().to_owned())
        };
        match ForgeService::load().and_then(|mut svc| {
            let updated_paths = svc.set_claude_locale(target.as_deref())?;
            Ok((svc.config.claude_locale, updated_paths))
        }) {
            Ok((saved_locale, updated_paths)) => json!({
                "success": true,
                "claudeLocale": saved_locale,
                "updatedPaths": updated_paths,
            })
            .to_string(),
            Err(e) => json!({
                "success": false,
                "error": e.to_string(),
            })
            .to_string(),
        }
    }
}
