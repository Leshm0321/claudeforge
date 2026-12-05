use crate::config::{AutoPolicy, ForgeConfig};
use crate::pipeline::{BuildOptions, ForgeService};
use crate::resolver::download_release;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, Condvar, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchedulerEvent {
    pub timestamp: DateTime<Utc>,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchedulerSnapshot {
    pub running: bool,
    pub checking: bool,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_check_at: Option<DateTime<Utc>>,
    pub pending_update_version: Option<String>,
    pub last_message: String,
    pub recent_events: Vec<SchedulerEvent>,
}

struct InnerState {
    checking: bool,
    last_run_at: Option<DateTime<Utc>>,
    pending_update_version: Option<String>,
    last_message: String,
    recent_events: Vec<SchedulerEvent>,
    force_tick: bool,
}

impl InnerState {
    fn new() -> Self {
        Self {
            checking: false,
            last_run_at: None,
            pending_update_version: None,
            last_message: "守护线程尚未启动".into(),
            recent_events: Vec::new(),
            force_tick: false,
        }
    }

    fn push_event(&mut self, level: &str, message: impl Into<String>) {
        let msg = message.into();
        self.last_message = msg.clone();
        self.recent_events.push(SchedulerEvent {
            timestamp: Utc::now(),
            level: level.to_owned(),
            message: msg,
        });
        if self.recent_events.len() > 40 {
            let drain = self.recent_events.len() - 40;
            self.recent_events.drain(0..drain);
        }
    }
}

pub struct SchedulerDaemon {
    running: Arc<AtomicBool>,
    state: Arc<(Mutex<InnerState>, Condvar)>,
}

impl SchedulerDaemon {
    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<SchedulerDaemon> = OnceLock::new();
        INSTANCE.get_or_init(|| Self {
            running: Arc::new(AtomicBool::new(false)),
            state: Arc::new((Mutex::new(InnerState::new()), Condvar::new())),
        })
    }

    /// Start the background polling thread if not already running.
    pub fn start(&self) -> SchedulerSnapshot {
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            let running = Arc::clone(&self.running);
            let pair = Arc::clone(&self.state);
            {
                let mut guard = pair.0.lock().unwrap();
                guard.push_event("info", "后台定时轮询守护线程已启动");
            }
            thread::Builder::new()
                .name("claudeforge-scheduler".into())
                .spawn(move || {
                    daemon_loop(running, pair);
                })
                .expect("failed to spawn scheduler daemon thread");
        }
        self.snapshot()
    }

    /// Gracefully stop the background polling thread.
    pub fn stop(&self) -> SchedulerSnapshot {
        if self.running.swap(false, Ordering::SeqCst) {
            let (lock, cvar) = &*self.state;
            let mut guard = lock.lock().unwrap();
            guard.push_event("info", "后台定时轮询守护线程已停止");
            cvar.notify_all();
        }
        self.snapshot()
    }

    /// Wake the daemon immediately to run one check cycle out-of-band.
    pub fn trigger_now(&self) -> SchedulerSnapshot {
        if !self.running.load(Ordering::SeqCst) {
            self.start();
        }
        let (lock, cvar) = &*self.state;
        let mut guard = lock.lock().unwrap();
        guard.force_tick = true;
        guard.push_event("info", "已触发后台立即检查...");
        cvar.notify_all();
        drop(guard);
        self.snapshot()
    }

    pub fn snapshot(&self) -> SchedulerSnapshot {
        let cfg = ForgeConfig::load().unwrap_or_default();
        let guard = self.state.0.lock().unwrap();
        SchedulerSnapshot {
            running: self.running.load(Ordering::SeqCst),
            checking: guard.checking,
            last_run_at: guard.last_run_at.or(cfg.last_check_at),
            next_check_at: cfg.next_check_at(),
            pending_update_version: guard.pending_update_version.clone(),
            last_message: guard.last_message.clone(),
            recent_events: guard.recent_events.clone(),
        }
    }
}

fn daemon_loop(running: Arc<AtomicBool>, pair: Arc<(Mutex<InnerState>, Condvar)>) {
    let (lock, cvar) = &*pair;

    while running.load(Ordering::SeqCst) {
        let forced = {
            let mut guard = lock.lock().unwrap();
            let f = guard.force_tick;
            guard.force_tick = false;
            f
        };

        let should_run = forced
            || ForgeConfig::load()
                .map(|c| c.is_check_due(Utc::now()))
                .unwrap_or(false);

        if should_run {
            run_single_cycle(&pair);
        }

        // Sleep up to 60s, waking immediately on stop() or trigger_now().
        let guard = lock.lock().unwrap();
        if !running.load(Ordering::SeqCst) {
            break;
        }
        if !guard.force_tick {
            let _ = cvar.wait_timeout(guard, Duration::from_secs(60)).unwrap();
        }
    }
}

fn run_single_cycle(pair: &Arc<(Mutex<InnerState>, Condvar)>) {
    let (lock, _) = &**pair;
    {
        let mut guard = lock.lock().unwrap();
        guard.checking = true;
    }

    let result = (|| -> crate::ForgeResult<String> {
        let mut svc = ForgeService::load()?;
        let diag = svc.diagnose();
        let rel = svc.check_latest_official()?;
        let installed = diag.installed_version.unwrap_or_else(|| "unknown".into());

        if installed == rel.version {
            return Ok(format!("已是最新版本 ({installed})，无需更新"));
        }

        match svc.config.auto_policy {
            AutoPolicy::NotifyOnly => Ok(format!(
                "发现新版本 {}（当前 {}），按策略仅通知等待确认",
                rel.version, installed
            )),
            AutoPolicy::DownloadOnly => {
                let dl = download_release(
                    &rel,
                    &ForgeConfig::downloads_dir(),
                    svc.config.proxy_url.as_deref(),
                )?;
                Ok(format!(
                    "已后台下载新版本 {} ({} bytes)，等待手动构建",
                    rel.version, dl.bytes
                ))
            }
            AutoPolicy::AutoBuild => {
                let dl = download_release(
                    &rel,
                    &ForgeConfig::downloads_dir(),
                    svc.config.proxy_url.as_deref(),
                )?;
                let report = svc.run_build(&BuildOptions {
                    local_package: Some(dl.path),
                    fetch_official: false,
                    target_version: None,
                    patch_only: false,
                    no_launch: true,
                })?;
                Ok(format!(
                    "后台自动构建完成 [{}] 版本 {}（校验 {} 条目）",
                    report.status, report.version, report.verified_entries
                ))
            }
        }
    })();

    let mut guard = lock.lock().unwrap();
    guard.checking = false;
    guard.last_run_at = Some(Utc::now());
    match result {
        Ok(msg) => {
            if msg.contains("发现新版本") || msg.contains("已后台下载") {
                if let Ok(cfg) = ForgeConfig::load() {
                    guard.pending_update_version = cfg.last_remote_version;
                }
            }
            guard.push_event("info", msg);
        }
        Err(e) => {
            guard.push_event("error", format!("定时检查失败: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_start_and_stop_lifecycle() {
        let daemon = SchedulerDaemon::global();
        let s1 = daemon.start();
        assert!(s1.running);
        let s2 = daemon.stop();
        assert!(!s2.running);
    }
}
