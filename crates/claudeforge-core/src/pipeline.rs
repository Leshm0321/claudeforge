use crate::asar::{AsarArchive, verify_asar_bytes};
use crate::backup::{BackupRecord, BackupStore};
use crate::config::ForgeConfig;
use crate::error::{ForgeError, ForgeResult};
use crate::platform::{
    EnvironmentDiagnosis, LogVerifyReport, apply_claude_locale, apply_platform_integrity_and_sign,
    clear_claude_locale_lock, copy_packaged_layout_to_loose, default_install_dir,
    detect_installed_version, diagnose_environment, extract_zip_package,
    find_packaged_windows_claude_dir, inspect_macos_code_sign, launch_claude_app,
    quit_claude_app, register_windows_loose_layout, repair_opc_encoded_paths,
    resolve_asar_and_exe, verify_main_logs, describe_macos_resign_identity_warning,
};
use crate::recipe::{PatchStatus, PatchStepResult, RecipeManifest, apply_recipe};
use crate::resolver::{
    OfficialReleaseInfo, ReleaseCatalogItem, download_release_with_progress,
    list_official_releases, resolve_latest_release, resolve_release_by_version,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildOptions {
    /// Optional local `.msix` / `.zip` / `.dmg` package to deploy before patching.
    pub local_package: Option<String>,
    /// Fetch and download the latest official release before building.
    pub fetch_official: bool,
    /// Optional explicit official version to resolve & build (e.g. "18.35363.2").
    #[serde(default)]
    pub target_version: Option<String>,
    /// Skip stopping/registering/launching; only patch the existing `app.asar`.
    pub patch_only: bool,
    /// Do not relaunch Claude after building.
    pub no_launch: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildReport {
    pub success: bool,
    pub status: String,
    pub version: String,
    pub target_chunk: String,
    pub old_header_sha256: String,
    pub new_header_sha256: String,
    pub delta_bytes: i64,
    pub verified_entries: usize,
    pub integrity_sites_updated: usize,
    pub steps: Vec<PatchStepResult>,
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub success: bool,
    pub version: String,
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRunReport {
    pub asar_path: String,
    pub target_chunk: String,
    pub chunk_bytes: u64,
    pub status: String,
    pub steps: Vec<PatchStepResult>,
    pub delta_bytes: i64,
    pub verified_entries: usize,
}

pub struct ForgeService {
    pub config: ForgeConfig,
    pub recipe: RecipeManifest,
    pub backups: BackupStore,
}

impl ForgeService {
    pub fn load() -> ForgeResult<Self> {
        let config = ForgeConfig::load()?;
        let recipe = RecipeManifest::embedded_default()?;
        let backups = BackupStore::new(ForgeConfig::backups_dir());
        Ok(Self {
            config,
            recipe,
            backups,
        })
    }

    pub fn diagnose(&self) -> EnvironmentDiagnosis {
        diagnose_environment(&self.config, &self.recipe)
    }

    pub fn check_latest_official(&mut self) -> ForgeResult<OfficialReleaseInfo> {
        let info = resolve_latest_release(
            &self.recipe.release_endpoints,
            self.config.proxy_url.as_deref(),
        )?;
        self.config.last_check_at = Some(Utc::now());
        self.config.last_remote_version = Some(info.version.clone());
        let _ = self.config.save();
        Ok(info)
    }

    pub fn list_official_releases(&self) -> ForgeResult<Vec<ReleaseCatalogItem>> {
        list_official_releases(
            &self.recipe.release_endpoints,
            self.config.proxy_url.as_deref(),
        )
    }

    pub fn list_backups(&self) -> ForgeResult<Vec<BackupRecord>> {
        self.backups.list_backups()
    }

    pub fn verify_logs(&self) -> LogVerifyReport {
        verify_main_logs()
    }

    /// Persist preferred Claude Desktop locale and write it to Claude config.json files.
    pub fn set_claude_locale(&mut self, locale: Option<&str>) -> ForgeResult<Vec<String>> {
        let cleaned = locale
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        self.config.claude_locale = cleaned.clone();
        self.config.save()?;
        if let Some(loc) = cleaned {
            apply_claude_locale(&loc)
        } else {
            clear_claude_locale_lock()?;
            Ok(Vec::new())
        }
    }

    /// Read-only in-memory dry-run against any `app.asar` file (zero disk writes).
    pub fn dry_run_asar(&self, asar_path: &std::path::Path) -> ForgeResult<DryRunReport> {
        let raw = fs::read(asar_path)?;
        let archive = AsarArchive::parse(&raw)?;
        let (target_meta, chunk_bytes) =
            archive.find_entry_by_markers(&self.recipe.target_chunk_markers)?;
        let chunk_text = String::from_utf8(chunk_bytes)
            .map_err(|e| ForgeError::InvalidAsar(format!("target chunk is not valid UTF-8: {e}")))?;

        let outcome = apply_recipe(&chunk_text, &self.recipe)?;
        if outcome.status == PatchStatus::AlreadyPatched {
            return Ok(DryRunReport {
                asar_path: asar_path.display().to_string(),
                target_chunk: target_meta.path,
                chunk_bytes: target_meta.size,
                status: "ALREADY_PATCHED".into(),
                steps: Vec::new(),
                delta_bytes: 0,
                verified_entries: archive.list_files().len(),
            });
        }

        let rebuilt = archive
            .rebuild_with_replaced_entry(&target_meta.path, outcome.patched_text.as_bytes())?;
        Ok(DryRunReport {
            asar_path: asar_path.display().to_string(),
            target_chunk: target_meta.path,
            chunk_bytes: target_meta.size,
            status: "DRY_RUN_OK".into(),
            steps: outcome.steps,
            delta_bytes: rebuilt.delta,
            verified_entries: rebuilt.verified_entries,
        })
    }

    /// Execute the end-to-end idempotent build & patch pipeline.
    pub fn run_build(&mut self, opts: &BuildOptions) -> ForgeResult<BuildReport> {
        self.run_build_with_progress(opts, |_| {})
    }

    /// Execute the build pipeline while streaming live log lines via `emit`.
    pub fn run_build_with_progress<F>(
        &mut self,
        opts: &BuildOptions,
        mut emit: F,
    ) -> ForgeResult<BuildReport>
    where
        F: FnMut(&str),
    {
        let mut logs = Vec::new();
        let install_dir = default_install_dir(&self.config);
        let (asar_path, exe_path) = resolve_asar_and_exe(&install_dir);

        // Step 1: Optional official fetch (latest or explicit version) or local package extraction
        let mut package_to_extract: Option<PathBuf> = opts.local_package.as_ref().map(PathBuf::from);
        let target_ver = opts
            .target_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if package_to_extract.is_none() && (target_ver.is_some() || opts.fetch_official) {
            let rel = if let Some(ver) = target_ver {
                log_step(&mut logs, &mut emit, format!("解析指定官方版本: {ver}..."));
                let r = resolve_release_by_version(
                    ver,
                    &self.recipe.release_endpoints,
                    self.config.proxy_url.as_deref(),
                )?;
                log_step(
                    &mut logs,
                    &mut emit,
                    format!("已定位官方版本: {} ({})", r.version, r.filename),
                );
                r
            } else {
                log_step(&mut logs, &mut emit, "检查官网最新版本...");
                let r = self.check_latest_official()?;
                log_step(
                    &mut logs,
                    &mut emit,
                    format!("发现官网版本: {} ({})", r.version, r.filename),
                );
                r
            };
            let dl = download_release_with_progress(
                &rel,
                &ForgeConfig::downloads_dir(),
                self.config.proxy_url.as_deref(),
                |done, total| {
                    let mb = done as f64 / (1024.0 * 1024.0);
                    if let Some(t) = total {
                        let tmb = t as f64 / (1024.0 * 1024.0);
                        emit(&format!("正在下载安装包: {mb:.1} / {tmb:.1} MB"));
                    } else {
                        emit(&format!("正在下载安装包: {mb:.1} MB"));
                    }
                },
            )?;
            log_step(
                &mut logs,
                &mut emit,
                format!(
                    "{}: {} ({:.1} MB)",
                    if dl.cached { "命中本地缓存" } else { "下载完成" },
                    dl.path,
                    dl.bytes as f64 / (1024.0 * 1024.0)
                ),
            );
            package_to_extract = Some(PathBuf::from(dl.path));
        }

        if !opts.patch_only {
            log_step(&mut logs, &mut emit, "退出 Claude Desktop 进程...");
            quit_claude_app()?;
        }

        if let Some(pkg) = package_to_extract {
            let ext = pkg
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "msix" || ext == "zip" {
                log_step(&mut logs, &mut emit, format!("解压安装包到 {}...", install_dir.display()));
                let extracted = extract_zip_package(&pkg, &install_dir)?;
                log_step(&mut logs, &mut emit, format!("已解压 {extracted} 个文件"));
                if cfg!(target_os = "windows") && !opts.patch_only {
                    log_step(
                        &mut logs,
                        &mut emit,
                        "注册 Windows 松散布局 (AppxManifest.xml，首次需允许 UAC 提权)...",
                    );
                    register_windows_loose_layout(&install_dir)?;
                    log_step(&mut logs, &mut emit, "松散布局注册完成");
                }
            } else {
                log_step(
                    &mut logs,
                    &mut emit,
                    format!(
                        "已定位安装包 {}（非 ZIP/MSIX 格式，请确认已部署到 {}）",
                        pkg.display(),
                        install_dir.display()
                    ),
                );
            }
        } else if cfg!(target_os = "windows") && !asar_path.is_file() {
            if let Some(packaged_dir) = find_packaged_windows_claude_dir() {
                log_step(
                    &mut logs,
                    &mut emit,
                    format!(
                        "检测到本机已安装官方打包版 ({})，正在复制为松散布局...",
                        packaged_dir.display()
                    ),
                );
                let copied = copy_packaged_layout_to_loose(&packaged_dir, &install_dir)?;
                log_step(
                    &mut logs,
                    &mut emit,
                    format!("已复制 {copied} 个文件到 {}", install_dir.display()),
                );
                if !opts.patch_only {
                    log_step(
                        &mut logs,
                        &mut emit,
                        "注册 Windows 松散布局 (AppxManifest.xml，首次需允许 UAC 提权)...",
                    );
                    register_windows_loose_layout(&install_dir)?;
                    log_step(&mut logs, &mut emit, "松散布局注册完成");
                }
            }
        }

        if !asar_path.is_file() {
            return Err(ForgeError::Platform(format!(
                "未找到 app.asar: {}（请点击「从官网获取并构建」或导入官方安装包）",
                asar_path.display()
            )));
        }

        if cfg!(target_os = "windows") {
            let repaired = repair_opc_encoded_paths(&install_dir)?;
            if repaired > 0 {
                log_step(
                    &mut logs,
                    &mut emit,
                    format!("已修复 {repaired} 处 MSIX OPC 编码路径（%40 -> @）"),
                );
            }
        }

        let version = detect_installed_version(&install_dir).unwrap_or_else(|| "unknown".into());
        log_step(&mut logs, &mut emit, format!("检测到本地版本: {version}"));

        if cfg!(target_os = "macos") {
            let current_sign = inspect_macos_code_sign(&install_dir);
            if let Some(warning) = describe_macos_resign_identity_warning(
                current_sign.as_ref(),
                self.config.macos_sign_identity.as_deref(),
            ) {
                log_step(&mut logs, &mut emit, format!("⚠ {warning}"));
            }
        }

        // Step 2: Ensure pristine backup (idempotent source of truth)
        let had_backup = self.backups.has_backup(&version);
        let backup_rec = self
            .backups
            .ensure_backup(&version, &asar_path, exe_path.as_deref())?;
        if had_backup {
            log_step(
                &mut logs,
                &mut emit,
                format!("从原版备份重建（保证幂等）: {}", backup_rec.dir),
            );
            if let Some(exe) = &exe_path {
                let bak_exe = self.backups.backup_exe_path(&version);
                if bak_exe.is_file() {
                    fs::copy(&bak_exe, exe)?;
                }
            }
        } else {
            log_step(
                &mut logs,
                &mut emit,
                format!(
                    "已创建原版备份: {} (SHA256={}...)",
                    backup_rec.dir,
                    &backup_rec.asar_sha256[..16]
                ),
            );
        }

        // Step 3: Parse backup app.asar & locate target chunk
        let backup_asar = self.backups.backup_asar_path(&version);
        let raw = fs::read(&backup_asar)?;
        let archive = AsarArchive::parse(&raw)?;
        let (target_meta, chunk_bytes) =
            archive.find_entry_by_markers(&self.recipe.target_chunk_markers)?;
        log_step(
            &mut logs,
            &mut emit,
            format!("定位目标 chunk: {} ({} bytes)", target_meta.path, target_meta.size),
        );

        let chunk_text = String::from_utf8(chunk_bytes)
            .map_err(|e| ForgeError::InvalidAsar(format!("target chunk is not valid UTF-8: {e}")))?;

        // Step 4: Apply recipe
        let outcome = apply_recipe(&chunk_text, &self.recipe)?;
        if outcome.status == PatchStatus::AlreadyPatched {
            log_step(&mut logs, &mut emit, "目标 chunk 已包含补丁标记，无需重复修补");
            return Ok(BuildReport {
                success: true,
                status: "ALREADY_PATCHED".into(),
                version,
                target_chunk: target_meta.path,
                old_header_sha256: archive.header_sha256().to_owned(),
                new_header_sha256: archive.header_sha256().to_owned(),
                delta_bytes: 0,
                verified_entries: archive.list_files().len(),
                integrity_sites_updated: 0,
                steps: Vec::new(),
                logs,
            });
        }

        for s in &outcome.steps {
            log_step(
                &mut logs,
                &mut emit,
                format!("  ✓ {} [variant={}, x{}]", s.rule_id, s.matched_variant, s.replacements),
            );
        }

        // Step 5: Byte-splice rebuild & pre-write full-file SHA-256 verification
        let rebuilt = archive
            .rebuild_with_replaced_entry(&target_meta.path, outcome.patched_text.as_bytes())?;
        log_step(
            &mut logs,
            &mut emit,
            format!(
                "写盘前全文件哈希自检通过（{} 个条目, delta={} bytes）",
                rebuilt.verified_entries, rebuilt.delta
            ),
        );

        // Step 6: Atomic write & post-write verification
        let tmp_asar = asar_path.with_extension("asar.tmp");
        fs::write(&tmp_asar, &rebuilt.bytes)?;
        fs::rename(&tmp_asar, &asar_path)?;

        let written_raw = fs::read(&asar_path)?;
        let post_verify = verify_asar_bytes(&written_raw)?;
        log_step(
            &mut logs,
            &mut emit,
            format!(
                "写盘后二次复验通过（{}/{} 个条目）",
                post_verify.verified_entries, post_verify.total_entries
            ),
        );

        // Step 7: Update platform integrity hash & sign
        let hits = apply_platform_integrity_and_sign(
            &install_dir,
            &rebuilt.old_header_sha256,
            &rebuilt.new_header_sha256,
            self.config.macos_sign_identity.as_deref(),
        )?;
        log_step(
            &mut logs,
            &mut emit,
            format!("已更新平台完整性哈希（{hits} 处）并完成签名/校验适配"),
        );
        if cfg!(target_os = "macos") {
            let post_sign = inspect_macos_code_sign(&install_dir)
                .map(|s| s.summary)
                .unwrap_or_else(|| "已重签".into());
            log_step(
                &mut logs,
                &mut emit,
                format!(
                    "⚠ macOS 重签后状态: {} ({post_sign})。系统辅助功能权限未验证，请以目标副本内实际截图为准（若报未授权，请在 系统设置→辅助功能 移除旧 Claude 后重新添加实际运行的 .app）",
                    install_dir.display()
                ),
            );
        }

        self.config.last_build_at = Some(Utc::now());
        let _ = self.config.save();

        if let Some(ref loc) = self.config.claude_locale {
            let paths = apply_claude_locale(loc)?;
            log_step(
                &mut logs,
                &mut emit,
                format!("已应用界面语言配置: {loc}（更新 {} 处 config.json）", paths.len()),
            );
        }

        if !opts.no_launch && !opts.patch_only {
            log_step(&mut logs, &mut emit, "重启 Claude Desktop...");
            launch_claude_app(&install_dir)?;
        }

        Ok(BuildReport {
            success: true,
            status: "PATCH_OK".into(),
            version,
            target_chunk: target_meta.path,
            old_header_sha256: rebuilt.old_header_sha256,
            new_header_sha256: rebuilt.new_header_sha256,
            delta_bytes: rebuilt.delta,
            verified_entries: post_verify.verified_entries,
            integrity_sites_updated: hits,
            steps: outcome.steps,
            logs,
        })
    }

    /// Roll back `app.asar` (and `claude.exe` on Windows / `Info.plist` + codesign on macOS) from backup.
    pub fn run_restore(&self, target_version: Option<&str>) -> ForgeResult<RestoreReport> {
        let mut logs = Vec::new();
        let install_dir = default_install_dir(&self.config);
        let (asar_path, exe_path) = resolve_asar_and_exe(&install_dir);

        let version = target_version
            .map(str::to_owned)
            .or_else(|| detect_installed_version(&install_dir))
            .unwrap_or_else(|| "unknown".into());

        let bak_asar = self.backups.backup_asar_path(&version);
        if !bak_asar.is_file() {
            return Err(ForgeError::Backup(format!(
                "未找到版本 {version} 的原版备份: {}",
                bak_asar.display()
            )));
        }

        logs.push("退出 Claude Desktop 进程...".into());
        quit_claude_app()?;

        let current_hash = fs::read(&asar_path)
            .ok()
            .and_then(|b| AsarArchive::parse(&b).ok().map(|a| a.header_sha256().to_owned()));
        let bak_bytes = fs::read(&bak_asar)?;
        let restore_hash = AsarArchive::parse(&bak_bytes)?.header_sha256().to_owned();

        fs::write(&asar_path, &bak_bytes)?;
        logs.push(format!("已还原 app.asar（版本 {version}）"));

        if let Some(exe) = &exe_path {
            let bak_exe = self.backups.backup_exe_path(&version);
            if bak_exe.is_file() {
                fs::copy(&bak_exe, exe)?;
                logs.push("已还原原版 claude.exe".into());
            }
        } else {
            let old_h = current_hash.unwrap_or_else(|| restore_hash.clone());
            let hits = apply_platform_integrity_and_sign(
                &install_dir,
                &old_h,
                &restore_hash,
                self.config.macos_sign_identity.as_deref(),
            )?;
            logs.push(format!(
                "已还原 Info.plist 与 Electron Framework 完整性哈希（{hits} 处）并重新签名"
            ));
        }

        Ok(RestoreReport {
            success: true,
            version,
            logs,
        })
    }
}

fn log_step(logs: &mut Vec<String>, emit: &mut dyn FnMut(&str), msg: impl Into<String>) {
    let msg = msg.into();
    emit(&msg);
    logs.push(msg);
}
