use clap::{Parser, Subcommand};
use claudeforge_core::{BuildOptions, ForgeService, SchedulerDaemon};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "claudeforge",
    version,
    about = "ClaudeForge — Cross-platform Claude Desktop official fetcher & ASAR patch builder"
)]
struct Cli {
    /// Emit machine-readable JSON output
    #[arg(long, global = true)]
    json: bool,

    /// Override target Claude app path (e.g. "/Applications/Claude Magpie.app/Contents/Helpers/Claude.app")
    #[arg(long, global = true)]
    app_path: Option<String>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Diagnose local Claude Desktop installation, permissions, and patch status
    Diagnose,
    /// Check official Anthropic channels for the latest Claude Desktop release
    Check,
    /// List available official Claude Desktop channels & Windows historical releases
    Releases,
    /// Run the idempotent build & patch pipeline
    Build {
        /// Fetch and download the latest official release before building
        #[arg(long)]
        fetch_official: bool,
        /// Download and build an explicit official version (e.g. 18.35363.2)
        #[arg(long)]
        version: Option<String>,
        /// Path to a local .msix / .zip / .dmg installer package
        #[arg(long)]
        package: Option<String>,
        /// Only patch existing app.asar without stopping/registering/launching
        #[arg(long)]
        patch_only: bool,
        /// Do not launch Claude Desktop after building
        #[arg(long)]
        no_launch: bool,
    },
    /// Roll back app.asar (and claude.exe / Info.plist) from versioned pristine backup
    Restore {
        /// Optional specific version to restore (defaults to installed version)
        #[arg(long)]
        version: Option<String>,
    },
    /// Verify Claude Desktop main.log for active 3p CU/BU feature gates
    Verify,
    /// List saved pristine backups
    Backups,
    /// Show currently loaded patch recipe manifest
    Recipes,
    /// Read-only dry-run of patch rules + full ASAR rebuild & SHA-256 verification
    DryRun {
        /// Path to an app.asar file to test in memory (zero writes)
        #[arg(long)]
        asar: PathBuf,
    },
    /// Run background polling scheduler daemon in foreground (for LaunchAgent / Task Scheduler)
    Daemon {
        /// Trigger an immediate check on startup
        #[arg(long)]
        now: bool,
    },
    /// View declared resource languages or set Claude Desktop UI locale
    Locale {
        /// Set Claude Desktop locale (e.g. en-US, ja-JP, or "" to clear override)
        #[arg(long)]
        set: Option<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("ERROR: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> claudeforge_core::ForgeResult<()> {
    let mut service = ForgeService::load()?;
    if let Some(custom_path) = cli.app_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if cfg!(target_os = "macos") {
            service.config.macos_app_path = Some(custom_path.to_owned());
        } else {
            service.config.windows_install_dir = Some(custom_path.to_owned());
        }
    }

    match cli.command {
        Commands::Diagnose => {
            let diag = service.diagnose();
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&diag)?);
            } else {
                println!(
                    "ClaudeForge Environment Diagnosis ({}/{})",
                    diag.os, diag.arch
                );
                println!("  Install Dir : {}", diag.install_dir);
                println!(
                    "  Version     : {}",
                    diag.installed_version.as_deref().unwrap_or("unknown")
                );
                println!("  Patched     : {}", diag.is_patched);
                if let Some(sign) = &diag.target_code_sign {
                    println!("  Target Sign : {}", sign.summary);
                }
                for app in &diag.running_apps {
                    let sign_summary = app
                        .code_sign
                        .as_ref()
                        .map(|c| c.summary.as_str())
                        .unwrap_or("unknown");
                    println!(
                        "  Running Copy: PID {} -> {} ({sign_summary})",
                        app.pid, app.bundle_path
                    );
                }
                for c in &diag.checks {
                    let mark = match c.status.as_str() {
                        "ok" => "OK",
                        "unverified" => "UNVERIFIED",
                        "error" => "ERR",
                        _ => "WARN",
                    };
                    println!("  [{mark}] {}: {}", c.label, c.detail);
                }
            }
        }
        Commands::Check => {
            let rel = service.check_latest_official()?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rel)?);
            } else {
                println!("Latest Official Release ({}/{}):", rel.platform, rel.arch);
                println!("  Version  : {}", rel.version);
                println!("  Filename : {}", rel.filename);
                println!("  URL      : {}", rel.download_url);
                println!("  Source   : {}", rel.source);
            }
        }
        Commands::Releases => {
            let list = service.list_official_releases()?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                println!("Official Claude Desktop Releases ({}):", list.len());
                for item in list {
                    let date = item.pub_date.as_deref().unwrap_or("-");
                    println!(
                        "  {:<12} | {:<18} | {:<10} | {}",
                        item.version, item.channel_label, date, item.source
                    );
                }
            }
        }
        Commands::Build {
            fetch_official,
            version,
            package,
            patch_only,
            no_launch,
        } => {
            let opts = BuildOptions {
                local_package: package,
                fetch_official: fetch_official || version.is_some(),
                target_version: version,
                patch_only,
                no_launch,
            };
            let report = service.run_build(&opts)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                for line in &report.logs {
                    println!("==> {line}");
                }
                println!(
                    "DONE [{}] version={} verified={} delta={}B",
                    report.status, report.version, report.verified_entries, report.delta_bytes
                );
            }
        }
        Commands::Restore { version } => {
            let report = service.run_restore(version.as_deref())?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                for line in &report.logs {
                    println!("==> {line}");
                }
                println!("RESTORED version={}", report.version);
            }
        }
        Commands::Verify => {
            let report = service.verify_logs();
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("{}", report.summary);
                if let Some(p) = &report.log_path {
                    println!("  Log: {p}");
                }
            }
        }
        Commands::Backups => {
            let list = service.list_backups()?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else if list.is_empty() {
                println!("No backups stored yet.");
            } else {
                for b in list {
                    println!(
                        "  {} | {} bytes | sha256={}... | {}",
                        b.version,
                        b.asar_size,
                        &b.asar_sha256[..16],
                        b.dir
                    );
                }
            }
        }
        Commands::Recipes => {
            println!("{}", serde_json::to_string_pretty(&service.recipe)?);
        }
        Commands::DryRun { asar } => {
            let report = service.dry_run_asar(&asar)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "DRY-RUN [{}] chunk={} ({} bytes) verified={} delta={}B",
                    report.status,
                    report.target_chunk,
                    report.chunk_bytes,
                    report.verified_entries,
                    report.delta_bytes
                );
                for s in &report.steps {
                    println!("  ✓ {} [variant={}, x{}]", s.rule_id, s.matched_variant, s.replacements);
                }
            }
        }
        Commands::Daemon { now } => {
            let daemon = SchedulerDaemon::global();
            daemon.start();
            if now {
                daemon.trigger_now();
            }
            println!("ClaudeForge scheduler daemon running (press Ctrl+C to stop)...");
            loop {
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
        }
        Commands::Locale { set } => {
            if let Some(loc) = set {
                let target = if loc.trim().is_empty() {
                    None
                } else {
                    Some(loc.as_str())
                };
                let updated = service.set_claude_locale(target)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "claudeLocale": service.config.claude_locale,
                            "updatedPaths": updated,
                        }))?
                    );
                } else if let Some(l) = &service.config.claude_locale {
                    println!("已设置 Claude 界面语言为: {l} (更新 {} 处 config.json)", updated.len());
                    for p in updated {
                        println!("  -> {p}");
                    }
                } else {
                    println!("已清除语言覆盖设置（将跟随系统/应用默认）");
                }
            } else {
                let diag = service.diagnose();
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "declaredLocales": diag.declared_locales,
                            "currentClaudeLocale": diag.current_claude_locale,
                            "configuredLocale": service.config.claude_locale,
                        }))?
                    );
                } else {
                    println!(
                        "Declared Resource Locales ({}): {}",
                        diag.declared_locales.len(),
                        diag.declared_locales.join(", ")
                    );
                    println!(
                        "Current Claude config locale : {}",
                        diag.current_claude_locale.as_deref().unwrap_or("unset")
                    );
                    println!(
                        "ClaudeForge saved override   : {}",
                        service.config.claude_locale.as_deref().unwrap_or("follow-system")
                    );
                }
            }
        }
    }
    Ok(())
}
