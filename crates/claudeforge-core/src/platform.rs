use crate::asar::AsarArchive;
use crate::config::ForgeConfig;
use crate::error::{ForgeError, ForgeResult};
use crate::recipe::RecipeManifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn default_diag_status() -> String {
    "warn".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagItem {
    pub key: String,
    pub label: String,
    pub ok: bool,
    #[serde(default = "default_diag_status")]
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacosCodeSignInfo {
    pub target_path: String,
    pub identifier: Option<String>,
    pub team_identifier: Option<String>,
    pub signature_kind: String,
    pub authorities: Vec<String>,
    pub cdhash: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningAppBundle {
    pub pid: u32,
    pub bundle_path: String,
    pub executable_path: String,
    pub code_sign: Option<MacosCodeSignInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogVerifyReport {
    pub log_path: Option<String>,
    pub chicago_enabled: bool,
    pub teach_mode_detected: bool,
    pub computer_tool_count: usize,
    pub browser_tool_count: usize,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentDiagnosis {
    pub os: String,
    pub arch: String,
    pub install_dir: String,
    pub asar_path: String,
    pub exe_path: Option<String>,
    pub installed_version: Option<String>,
    pub asar_exists: bool,
    pub is_patched: bool,
    pub developer_mode_enabled: Option<bool>,
    pub declared_locales: Vec<String>,
    pub current_claude_locale: Option<String>,
    #[serde(default)]
    pub target_code_sign: Option<MacosCodeSignInfo>,
    #[serde(default)]
    pub running_apps: Vec<RunningAppBundle>,
    pub checks: Vec<DiagItem>,
    pub log_verify: LogVerifyReport,
}

pub fn default_install_dir(cfg: &ForgeConfig) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        cfg.macos_app_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/Applications/Claude.app"))
    }
    #[cfg(target_os = "windows")]
    {
        cfg.windows_install_dir
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                dirs::data_local_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("ClaudeDesktop")
            })
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = cfg;
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ClaudeDesktop")
    }
}

pub fn resolve_asar_and_exe(install_dir: &Path) -> (PathBuf, Option<PathBuf>) {
    #[cfg(target_os = "macos")]
    {
        (install_dir.join("Contents/Resources/app.asar"), None)
    }
    #[cfg(not(target_os = "macos"))]
    {
        (
            install_dir.join("app").join("resources").join("app.asar"),
            Some(install_dir.join("app").join("claude.exe")),
        )
    }
}

/// Replace all exact 64-byte ASCII hex occurrences of `old_hex` with `new_hex` in a binary/text file.
pub fn replace_exact_hex_in_file(path: &Path, old_hex: &str, new_hex: &str) -> ForgeResult<usize> {
    if old_hex.len() != new_hex.len() {
        return Err(ForgeError::Platform(format!(
            "hash length mismatch: {} vs {}",
            old_hex.len(),
            new_hex.len()
        )));
    }
    let mut bytes = fs::read(path)?;
    let needle = old_hex.as_bytes();
    let repl = new_hex.as_bytes();
    let finder = memchr::memmem::Finder::new(needle);

    let mut positions = Vec::new();
    let mut start = 0;
    while let Some(rel) = finder.find(&bytes[start..]) {
        let pos = start + rel;
        positions.push(pos);
        start = pos + needle.len();
    }

    if positions.is_empty() {
        return Ok(0);
    }

    for &pos in &positions {
        bytes[pos..pos + repl.len()].copy_from_slice(repl);
    }
    fs::write(path, &bytes)?;
    Ok(positions.len())
}

fn is_windows_file_lock_err(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

fn remove_stale_cfold_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            remove_stale_cfold_files(&p);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str())
            && name.contains(".cfold.")
        {
            let _ = fs::remove_file(&p);
        }
    }
}

/// Remove a file or directory tree while skipping individual Windows kernel-locked executables
/// (such as `cowork-svc.exe` while `CoworkVMService` is active).
pub fn remove_path_resilient(path: &Path) -> ForgeResult<()> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.file_type().is_dir() && !meta.file_type().is_symlink() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            remove_path_resilient(&entry.path())?;
        }
        if let Err(err) = fs::remove_dir(path)
            && !is_windows_file_lock_err(&err)
            && err.raw_os_error() != Some(145)
        {
            return Err(err.into());
        }
    } else if let Err(err) = fs::remove_file(path)
        && !is_windows_file_lock_err(&err)
    {
        return Err(err.into());
    }
    Ok(())
}

/// Write `incoming` bytes to `out_path`, gracefully handling Windows file locks by skipping
/// byte-identical binaries or moving the locked executable aside (`<name>.cfold.<pid>`).
pub fn write_bytes_resilient(out_path: &Path, incoming: &[u8]) -> ForgeResult<()> {
    match fs::write(out_path, incoming) {
        Ok(()) => Ok(()),
        Err(err) if is_windows_file_lock_err(&err) => {
            if out_path.is_file()
                && let Ok(existing) = fs::read(out_path)
                && existing == incoming
            {
                return Ok(());
            }
            let base_name = out_path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| ForgeError::Platform(format!("invalid path: {}", out_path.display())))?;
            let pid = std::process::id();
            let mut aside = out_path.with_file_name(format!("{base_name}.cfold.{pid}"));
            let mut idx = 1u32;
            while aside.exists() && idx <= 32 {
                aside = out_path.with_file_name(format!("{base_name}.cfold.{pid}.{idx}"));
                idx += 1;
            }
            fs::rename(out_path, &aside)?;
            fs::write(out_path, incoming)?;
            Ok(())
        }
        Err(err) => Err(err.into()),
    }
}

/// Clean old loose layout artifacts before extracting/copying a new version.
pub fn clean_loose_install_layout(install_dir: &Path) -> ForgeResult<()> {
    remove_stale_cfold_files(install_dir);
    for sub in ["app", "assets"] {
        let p = install_dir.join(sub);
        if p.exists() {
            remove_path_resilient(&p)?;
        }
    }
    for file in [
        "AppxManifest.xml",
        "AppxBlockMap.xml",
        "AppxSignature.p7x",
        "priconfig.xml",
        "resources.pri",
        "resources.scale-125.pri",
        "resources.scale-150.pri",
        "resources.scale-200.pri",
        "resources.scale-400.pri",
    ] {
        let p = install_dir.join(file);
        if p.is_file() {
            let _ = fs::remove_file(&p);
        }
    }
    Ok(())
}

fn decode_percent_segment(seg: &str) -> String {
    let bytes = seg.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Decode OPC percent-encoded archive paths (used inside MSIX packages, e.g. `%40ant` -> `@ant`),
/// rejecting empty, absolute, or `..` traversal components.
pub fn decode_opc_percent_path(raw: &str) -> Option<PathBuf> {
    let norm = raw.replace('\\', "/");
    let mut pb = PathBuf::new();
    for seg in norm.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        let decoded = decode_percent_segment(seg);
        if decoded.is_empty()
            || decoded == "."
            || decoded == ".."
            || decoded.contains('/')
            || decoded.contains('\\')
            || decoded.contains(':')
        {
            return None;
        }
        pb.push(decoded);
    }
    if pb.as_os_str().is_empty() {
        None
    } else {
        Some(pb)
    }
}

/// Rename any `%XX`-encoded OPC paths inside an already-extracted loose Windows install
/// (such as `node_modules/%40ant` -> `node_modules/@ant` and `TrayIconTemplate%402x.png`).
pub fn repair_opc_encoded_paths(install_dir: &Path) -> ForgeResult<usize> {
    let roots = [
        install_dir.join("app").join("resources"),
        install_dir
            .join("app")
            .join("resources")
            .join("app.asar.unpacked")
            .join("node_modules"),
    ];
    let mut repaired = 0usize;
    for root in &roots {
        if !root.is_dir() {
            continue;
        }
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if !name_str.contains('%') {
                continue;
            }
            let decoded = decode_percent_segment(&name_str);
            if decoded == name_str || decoded.is_empty() || decoded.contains("..") {
                continue;
            }
            let target = root.join(&decoded);
            if !target.exists() {
                fs::rename(entry.path(), &target)?;
                repaired += 1;
            }
        }
    }
    Ok(repaired)
}

/// Extract a `.msix` (ZIP) archive into `dest_dir`.
pub fn extract_zip_package(archive_path: &Path, dest_dir: &Path) -> ForgeResult<usize> {
    clean_loose_install_layout(dest_dir)?;
    let is_msix = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("msix"));
    let file = fs::File::open(archive_path)?;
    let mut zip = zip::ZipArchive::new(file)?;
    fs::create_dir_all(dest_dir)?;

    let mut count = 0usize;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let rel_path = if is_msix {
            decode_opc_percent_path(entry.name())
        } else {
            entry.enclosed_name().map(PathBuf::from)
        };
        let Some(rel_path) = rel_path else {
            continue;
        };
        let out_path = dest_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            match fs::File::create(&out_path) {
                Ok(mut out) => {
                    if let Err(err) = std::io::copy(&mut entry, &mut out) {
                        if is_windows_file_lock_err(&err) {
                            drop(out);
                            let mut buf = Vec::new();
                            std::io::Read::read_to_end(&mut entry, &mut buf)?;
                            write_bytes_resilient(&out_path, &buf)?;
                        } else {
                            return Err(err.into());
                        }
                    }
                }
                Err(err) if is_windows_file_lock_err(&err) => {
                    let mut buf = Vec::new();
                    std::io::Read::read_to_end(&mut entry, &mut buf)?;
                    write_bytes_resilient(&out_path, &buf)?;
                }
                Err(err) => return Err(err.into()),
            }
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(target_os = "windows")]
fn find_windows_claude_package_full_name() -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    let candidates = [
        (
            HKEY_CURRENT_USER,
            r"Software\Classes\ActivatableClasses\Package",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\PackageRepository\Packages",
        ),
    ];
    for (hive, subkey) in candidates {
        if let Ok(key) = RegKey::predef(hive).open_subkey(subkey) {
            for name in key.enum_keys().flatten() {
                if parse_version_from_package_full_name(&name).is_some() {
                    return Some(name);
                }
            }
        }
    }
    None
}

/// Locate an existing packaged Claude Desktop directory under WindowsApps.
pub fn find_packaged_windows_claude_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Some(full_name) = find_windows_claude_package_full_name() {
            let candidate = PathBuf::from(r"C:\Program Files\WindowsApps").join(&full_name);
            if candidate.join("app").join("resources").join("app.asar").is_file() {
                return Some(candidate);
            }
        }
        let out = hidden_powershell(
            "(Get-AppxPackage -Name Claude -ErrorAction SilentlyContinue | Select-Object -First 1).InstallLocation",
        )
        .output()
        .ok()?;
        if out.status.success() {
            let loc = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !loc.is_empty() {
                let p = PathBuf::from(loc);
                if p.join("app").join("resources").join("app.asar").is_file() {
                    return Some(p);
                }
            }
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> ForgeResult<usize> {
    fs::create_dir_all(dst)?;
    let mut copied = 0usize;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copied += copy_dir_recursive(&path, &target)?;
        } else {
            match fs::copy(&path, &target) {
                Ok(_) => {}
                Err(err) if is_windows_file_lock_err(&err) => {
                    let bytes = fs::read(&path)?;
                    write_bytes_resilient(&target, &bytes)?;
                }
                Err(err) => return Err(err.into()),
            }
            copied += 1;
        }
    }
    Ok(copied)
}

/// Copy a packaged WindowsApps Claude installation into a writable loose layout directory.
pub fn copy_packaged_layout_to_loose(src_dir: &Path, dest_dir: &Path) -> ForgeResult<usize> {
    clean_loose_install_layout(dest_dir)?;
    fs::create_dir_all(dest_dir)?;
    let mut copied = 0usize;
    for entry in fs::read_dir(src_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.eq_ignore_ascii_case("AppxSignature.p7x")
            || name_str.eq_ignore_ascii_case("AppxBlockMap.xml")
        {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dest_dir.join(&name);
        if src_path.is_dir() {
            copied += copy_dir_recursive(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
            copied += 1;
        }
    }
    Ok(copied)
}

#[cfg(target_os = "windows")]
fn hidden_powershell(script: &str) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub fn parse_version_from_package_full_name(name: &str) -> Option<String> {
    if !name.starts_with("Claude_") {
        return None;
    }
    let version = name.split('_').nth(1)?;
    if version.is_empty() {
        return None;
    }
    Some(version.to_owned())
}

pub fn detect_installed_version(install_dir: &Path) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let plist = install_dir.join("Contents/Info.plist");
        let out = Command::new("/usr/libexec/PlistBuddy")
            .args(["-c", "Print :CFBundleShortVersionString"])
            .arg(&plist)
            .output()
            .ok()?;
        if out.status.success() {
            let v = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !v.is_empty() {
                return Some(v);
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        // Try AppxManifest.xml Identity Version="..." first
        let manifest = install_dir.join("AppxManifest.xml");
        if let Ok(text) = fs::read_to_string(&manifest)
            && let Ok(rx) = fancy_regex::Regex::new(r#"<Identity[^>]*Version="([^"]+)""#)
            && let Ok(Some(caps)) = rx.captures(&text)
            && let Some(m) = caps.get(1)
        {
            return Some(m.as_str().to_owned());
        }
        // Fallback: query Windows AppModel registry directly (zero PowerShell spawn)
        if let Some(full_name) = find_windows_claude_package_full_name() {
            return parse_version_from_package_full_name(&full_name);
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = install_dir;
        None
    }
}

pub fn detect_asar_patched(asar_path: &Path, recipe: &RecipeManifest) -> bool {
    let Ok(raw) = fs::read(asar_path) else {
        return false;
    };
    let Ok(archive) = AsarArchive::parse(&raw) else {
        return false;
    };
    let Ok((_, bytes)) = archive.find_entry_by_markers(&recipe.target_chunk_markers) else {
        return false;
    };
    let text = String::from_utf8_lossy(&bytes);
    fancy_regex::Regex::new(&recipe.already_patched_pattern)
        .ok()
        .and_then(|rx| rx.is_match(&text).ok())
        .unwrap_or(false)
}

pub fn check_windows_developer_mode() -> Option<bool> {
    #[cfg(target_os = "windows")]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_LOCAL_MACHINE;

        let enabled = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock")
            .and_then(|k| k.get_value::<u32, _>("AllowDevelopmentWithoutDevLicense"))
            .map(|v| v == 1)
            .unwrap_or(false);
        Some(enabled)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

pub fn quit_claude_app() -> ForgeResult<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("osascript")
            .args(["-e", "tell application \"Claude\" to quit"])
            .status();
        std::thread::sleep(std::time::Duration::from_secs(2));
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let _ = hidden_powershell(
            "Get-Process -Name 'claude' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue",
        )
        .status();
        for _ in 0..16 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let still_running = hidden_powershell(
                "if (Get-Process -Name 'claude' -ErrorAction SilentlyContinue) { 'RUNNING' }",
            )
            .output()
            .ok()
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "RUNNING");
            if !still_running {
                break;
            }
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Ok(())
    }
}

pub fn launch_claude_app(install_dir: &Path) -> ForgeResult<()> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open").arg(install_dir).status()?;
        if !status.success() {
            return Err(ForgeError::Platform("failed to launch Claude.app".into()));
        }
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let exe = install_dir.join("app").join("claude.exe");
        let cmd = format!(
            "$pkg = Get-AppxPackage -Name Claude -ErrorAction SilentlyContinue | Select-Object -First 1; \
             if ($pkg) {{ Start-Process ('shell:AppsFolder\\' + $pkg.PackageFamilyName + '!Claude') }} \
             elseif (Test-Path '{}') {{ Start-Process '{}' }}",
            exe.display(),
            exe.display()
        );
        let status = hidden_powershell(&cmd).status()?;
        if !status.success() {
            return Err(ForgeError::Platform("failed to launch Claude Desktop".into()));
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = install_dir;
        Ok(())
    }
}

const ELECTRON_ASAR_INTEGRITY_SENTINEL: &[u8; 32] = b"AGbevlPCksUGKNL8TSn7wGmJEuJsXb2A";

/// Compute the 32-byte SHA-256 digest embedded in macOS `Electron Framework` for `ElectronAsarIntegrity`.
/// Entries in `Info.plist` (`key + algorithm + hash`) are sorted ascending by key and concatenated as UTF-8.
pub fn compute_electron_asar_integrity_digest(info_plist_path: &Path) -> ForgeResult<Option<[u8; 32]>> {
    let val = plist::Value::from_file(info_plist_path)
        .map_err(|e| ForgeError::Platform(format!("failed to parse {}: {e}", info_plist_path.display())))?;
    let Some(root) = val.as_dictionary() else {
        return Ok(None);
    };
    let Some(eai) = root.get("ElectronAsarIntegrity").and_then(|v| v.as_dictionary()) else {
        return Ok(None);
    };

    let mut entries: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (k, entry_val) in eai {
        let Some(dict) = entry_val.as_dictionary() else {
            return Err(ForgeError::Platform(format!(
                "ElectronAsarIntegrity entry `{k}` is not a dictionary in {}",
                info_plist_path.display()
            )));
        };
        let alg = dict
            .get("algorithm")
            .and_then(|v| v.as_string())
            .ok_or_else(|| {
                ForgeError::Platform(format!(
                    "ElectronAsarIntegrity entry `{k}` missing string `algorithm`"
                ))
            })?;
        let hash = dict
            .get("hash")
            .and_then(|v| v.as_string())
            .ok_or_else(|| {
                ForgeError::Platform(format!(
                    "ElectronAsarIntegrity entry `{k}` missing string `hash`"
                ))
            })?;
        entries.insert(k.clone(), (alg.to_owned(), hash.to_owned()));
    }

    if entries.is_empty() {
        return Ok(None);
    }

    let mut hasher = Sha256::new();
    for (k, (alg, hash)) in entries {
        hasher.update(k.as_bytes());
        hasher.update(alg.as_bytes());
        hasher.update(hash.as_bytes());
    }
    let out: [u8; 32] = hasher.finalize().into();
    Ok(Some(out))
}

/// Update `Resources/app.asar` hash in `Contents/Info.plist`, falling back to replacing whatever
/// hash string is currently recorded under `ElectronAsarIntegrity.Resources/app.asar.hash`.
pub fn sync_macos_info_plist_asar_hash(
    info_plist_path: &Path,
    old_header_hash: &str,
    new_header_hash: &str,
) -> ForgeResult<usize> {
    if !info_plist_path.is_file() {
        return Ok(0);
    }
    let mut hits = if old_header_hash.len() == new_header_hash.len() {
        replace_exact_hex_in_file(info_plist_path, old_header_hash, new_header_hash)?
    } else {
        0
    };
    if hits > 0 {
        return Ok(hits);
    }

    if let Ok(val) = plist::Value::from_file(info_plist_path)
        && let Some(existing_hash) = val
            .as_dictionary()
            .and_then(|d| d.get("ElectronAsarIntegrity"))
            .and_then(|v| v.as_dictionary())
            .and_then(|d| d.get("Resources/app.asar"))
            .and_then(|v| v.as_dictionary())
            .and_then(|d| d.get("hash"))
            .and_then(|v| v.as_string())
        && existing_hash != new_header_hash
        && existing_hash.len() == new_header_hash.len()
    {
        hits = replace_exact_hex_in_file(info_plist_path, existing_hash, new_header_hash)?;
    }
    Ok(hits)
}

/// Update every Mach-O slice in `Electron Framework` that carries the Electron 45+ integrity sentinel.
pub fn patch_electron_framework_asar_integrity(
    framework_path: &Path,
    new_digest: &[u8; 32],
) -> ForgeResult<usize> {
    if !framework_path.is_file() {
        return Ok(0);
    }
    let mut bytes = fs::read(framework_path)?;
    let finder = memchr::memmem::Finder::new(ELECTRON_ASAR_INTEGRITY_SENTINEL);
    let mut positions = Vec::new();
    let mut start = 0usize;
    while let Some(rel) = finder.find(&bytes[start..]) {
        let pos = start + rel;
        positions.push(pos);
        start = pos + ELECTRON_ASAR_INTEGRITY_SENTINEL.len();
    }

    let mut patched = 0usize;
    for pos in positions {
        if pos + 66 <= bytes.len() && bytes[pos + 32] == 0x01 && bytes[pos + 33] == 0x01 {
            bytes[pos + 34..pos + 66].copy_from_slice(new_digest);
            patched += 1;
        }
    }

    if patched > 0 {
        fs::write(framework_path, &bytes)?;
    }
    Ok(patched)
}

/// Recompute the `ElectronAsarIntegrity` digest from `Contents/Info.plist` and write it into
/// `Contents/Frameworks/Electron Framework.framework/...` across all Mach-O slices.
pub fn sync_macos_electron_framework_integrity(install_dir: &Path) -> ForgeResult<usize> {
    let info_plist = install_dir.join("Contents").join("Info.plist");
    if !info_plist.is_file() {
        return Ok(0);
    }
    let Some(digest) = compute_electron_asar_integrity_digest(&info_plist)? else {
        return Ok(0);
    };

    let fw_dir = install_dir
        .join("Contents")
        .join("Frameworks")
        .join("Electron Framework.framework");
    let primary = fw_dir.join("Versions").join("A").join("Electron Framework");
    let fallback = fw_dir.join("Electron Framework");
    let framework_path = if primary.is_file() { primary } else { fallback };
    patch_electron_framework_asar_integrity(&framework_path, &digest)
}

/// Update platform integrity hashes (Info.plist + Electron Framework on macOS, claude.exe on Windows) and sign/register.
pub fn apply_platform_integrity_and_sign(
    install_dir: &Path,
    old_header_hash: &str,
    new_header_hash: &str,
    macos_sign_identity: Option<&str>,
) -> ForgeResult<usize> {
    #[cfg(target_os = "macos")]
    {
        let contents = install_dir.join("Contents");
        let root_plist = contents.join("Info.plist");
        let mut updated =
            sync_macos_info_plist_asar_hash(&root_plist, old_header_hash, new_header_hash)?;
        for entry in walkdir::WalkDir::new(&contents)
            .into_iter()
            .filter_map(Result::ok)
        {
            if entry.file_name() == "Info.plist"
                && entry.file_type().is_file()
                && entry.path() != root_plist
            {
                updated += replace_exact_hex_in_file(entry.path(), old_header_hash, new_header_hash)?;
            }
        }
        updated += sync_macos_electron_framework_integrity(install_dir)?;
        let identity = macos_sign_identity
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("-");
        let status = Command::new("codesign")
            .args(["--force", "--deep", "--sign", identity])
            .arg(install_dir)
            .status()?;
        if !status.success() {
            return Err(ForgeError::Platform(format!(
                "codesign failed with identity `{identity}`"
            )));
        }
        Ok(updated)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = macos_sign_identity;
        let exe_path = install_dir.join("app").join("claude.exe");
        let hits = replace_exact_hex_in_file(&exe_path, old_header_hash, new_header_hash)?;
        if hits == 0 {
            return Err(ForgeError::Platform(
                "old ASAR header hash not found in claude.exe; please rollback".into(),
            ));
        }
        Ok(hits)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (install_dir, old_header_hash, new_header_hash, macos_sign_identity);
        Ok(0)
    }
}

#[cfg(target_os = "windows")]
fn is_windows_admin() -> bool {
    let out = hidden_powershell(
        "([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)",
    )
    .output();
    matches!(out, Ok(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).trim().eq_ignore_ascii_case("True"))
}

/// Register Windows loose MSIX layout (auto-elevates via UAC and enables Developer Mode if needed).
pub fn register_windows_loose_layout(install_dir: &Path) -> ForgeResult<()> {
    #[cfg(target_os = "windows")]
    {
        let manifest = install_dir.join("AppxManifest.xml");
        if !manifest.is_file() {
            return Err(ForgeError::Platform(format!(
                "AppxManifest.xml not found in {}",
                install_dir.display()
            )));
        }

        let install_str = install_dir.display().to_string().replace('\'', "''");
        let manifest_str = manifest.display().to_string().replace('\'', "''");
        let target_ver = detect_installed_version(install_dir)
            .unwrap_or_default()
            .replace('\'', "''");

        // Fast check: is it already registered at `install_dir` (and matching version if known)?
        let ver_filter = if target_ver.is_empty() {
            String::new()
        } else {
            format!(" -and $_.Version -eq '{target_ver}'")
        };
        let check_script = format!(
            "$reg = Get-AppxPackage -Name Claude -ErrorAction SilentlyContinue | Where-Object {{ $_.InstallLocation -eq '{install_str}'{ver_filter} }}; \
             if ($reg) {{ 'OK' }}"
        );
        if let Ok(out) = hidden_powershell(&check_script).output()
            && out.status.success()
            && String::from_utf8_lossy(&out.stdout).trim() == "OK"
        {
            return Ok(());
        }

        let remove_filter = if target_ver.is_empty() {
            format!("$_.InstallLocation -and ($_.InstallLocation -ne '{install_str}')")
        } else {
            format!(
                "($_.InstallLocation -and ($_.InstallLocation -ne '{install_str}')) -or ($_.Version -ne '{target_ver}')"
            )
        };
        let reg_script = format!(
            "$ErrorActionPreference='Stop'\r\n\
             $unlock='HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AppModelUnlock'\r\n\
             if (-not (Test-Path $unlock)) {{ New-Item -Path $unlock -Force | Out-Null }}\r\n\
             $dev = (Get-ItemProperty -Path $unlock -ErrorAction SilentlyContinue).AllowDevelopmentWithoutDevLicense\r\n\
             if ($dev -ne 1) {{ New-ItemProperty -Path $unlock -Name AllowDevelopmentWithoutDevLicense -PropertyType DWord -Value 1 -Force | Out-Null }}\r\n\
             $trusted = (Get-ItemProperty -Path $unlock -ErrorAction SilentlyContinue).AllowAllTrustedApps\r\n\
             if ($trusted -ne 1) {{ New-ItemProperty -Path $unlock -Name AllowAllTrustedApps -PropertyType DWord -Value 1 -Force | Out-Null }}\r\n\
             $inst = Get-AppxPackage -Name Claude -ErrorAction SilentlyContinue | Where-Object {{ {remove_filter} }}\r\n\
             if ($inst) {{ $inst | Remove-AppxPackage }}\r\n\
             $reg = Get-AppxPackage -Name Claude -ErrorAction SilentlyContinue | Where-Object {{ $_.InstallLocation -eq '{install_str}'{ver_filter} }}\r\n\
             if (-not $reg) {{ Add-AppxPackage -Register '{manifest_str}' -ForceUpdateFromAnyVersion }}\r\n"
        );

        if is_windows_admin() {
            let out = hidden_powershell(&reg_script).output()?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err(ForgeError::Platform(format!(
                    "Windows loose Appx registration failed: {err}"
                )));
            }
        } else {
            let tmp_ps1 = std::env::temp_dir().join(format!(
                "claudeforge-register-{}.ps1",
                std::process::id()
            ));
            fs::write(&tmp_ps1, reg_script.as_bytes())?;
            let tmp_str = tmp_ps1.display().to_string().replace('\'', "''");
            let elevate_cmd = format!(
                "Start-Process powershell -Verb RunAs -WindowStyle Hidden -Wait -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File','{tmp_str}')"
            );
            let out = hidden_powershell(&elevate_cmd).output();
            let _ = fs::remove_file(&tmp_ps1);
            let out = out?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err(ForgeError::Platform(format!(
                    "需要管理员权限注册松散 MSIX（请允许 UAC 提权）: {err}"
                )));
            }
        }

        // Verify registration succeeded
        let verify_out = hidden_powershell(&check_script).output()?;
        if String::from_utf8_lossy(&verify_out.stdout).trim() != "OK" {
            return Err(ForgeError::Platform(
                "松散 MSIX 注册未生效（请确认已允许 UAC 提权并开启开发者模式）".into(),
            ));
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = install_dir;
        Ok(())
    }
}

pub fn verify_main_logs() -> LogVerifyReport {
    let candidates: Vec<PathBuf> = {
        #[cfg(target_os = "macos")]
        {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
            vec![
                home.join("Library/Logs/Claude-3p/main.log"),
                home.join("Library/Logs/Claude/main.log"),
            ]
        }
        #[cfg(not(target_os = "macos"))]
        {
            let local = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
            vec![
                local.join("Claude-3p").join("logs").join("main.log"),
                local.join("Claude").join("logs").join("main.log"),
            ]
        }
    };

    let Some(log_path) = candidates.into_iter().find(|p| p.is_file()) else {
        return LogVerifyReport {
            log_path: None,
            chicago_enabled: false,
            teach_mode_detected: false,
            computer_tool_count: 0,
            browser_tool_count: 0,
            summary: "未找到 Claude main.log（首次启动后会自动生成）".into(),
        };
    };

    let content = fs::read_to_string(&log_path).unwrap_or_default();
    let chicago_line = content
        .lines()
        .rev()
        .find(|l| l.contains("[chicago] GrowthBook"));
    let chicago_enabled = chicago_line.is_some_and(|l| l.contains("enabled=true"));
    let teach_mode_detected = chicago_line.is_some_and(|l| l.contains("teachModeEnabled"));

    let bridge_line = content
        .lines()
        .rev()
        .find(|l| l.contains("connecting DO bridge with:"));

    let computer_tool_count = bridge_line
        .map(|l| {
            fancy_regex::Regex::new(r"computer_[a-z_]+")
                .map(|rx| rx.find_iter(l).count())
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let browser_tool_count = bridge_line
        .map(|l| {
            fancy_regex::Regex::new(r"Claude_Browser__")
                .map(|rx| rx.find_iter(l).count())
                .unwrap_or(0)
        })
        .unwrap_or(0);

    let summary = if cfg!(target_os = "macos") {
        if chicago_enabled && teach_mode_detected {
            format!(
                "补丁门控生效（chicago enabled=true, computer_*={computer_tool_count}, Browser={browser_tool_count}；系统辅助功能权限未验证，请以实际截图为准）"
            )
        } else if chicago_enabled {
            format!(
                "补丁门控已启用（computer_*={computer_tool_count}, Browser={browser_tool_count}；系统辅助功能权限未验证，请以实际截图为准）"
            )
        } else {
            "日志中暂未检测到 chicago enabled=true（重启 Claude 后再刷新验收；系统隐私权限仍需实际截图确认）"
                .into()
        }
    } else if chicago_enabled && teach_mode_detected {
        format!(
            "3p 补丁已验证生效（chicago enabled=true, computer_*={computer_tool_count}, Browser={browser_tool_count}）"
        )
    } else if chicago_enabled {
        format!("chicago 已启用（computer_*={computer_tool_count}, Browser={browser_tool_count}）")
    } else {
        "日志中暂未检测到 chicago enabled=true（重启 Claude 后再刷新验收）".into()
    };

    LogVerifyReport {
        log_path: Some(log_path.display().to_string()),
        chicago_enabled,
        teach_mode_detected,
        computer_tool_count,
        browser_tool_count,
        summary,
    }
}

const FALLBACK_LOCALES: &[&str] = &[
    "en-US", "de-DE", "es-ES", "es-419", "fr-FR", "hi-IN", "id-ID", "it-IT", "ja-JP", "ko-KR",
    "pt-BR",
];

pub fn parse_appx_manifest_locales(xml: &str) -> Vec<String> {
    let mut locales = Vec::new();
    let Ok(rx) = fancy_regex::Regex::new(r#"<Resource\s+[^>]*Language="([^"]+)""#) else {
        return locales;
    };
    for caps in rx.captures_iter(xml).flatten() {
        if let Some(m) = caps.get(1) {
            let lang = m.as_str().trim();
            if !lang.is_empty() && !locales.iter().any(|x| x == lang) {
                locales.push(lang.to_owned());
            }
        }
    }
    locales
}

pub fn detect_declared_locales(install_dir: &Path) -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        let manifest = install_dir.join("AppxManifest.xml");
        if let Ok(xml) = fs::read_to_string(&manifest) {
            let list = parse_appx_manifest_locales(&xml);
            if !list.is_empty() {
                return list;
            }
        }
        if let Some(pkg_dir) = find_packaged_windows_claude_dir()
            && let Ok(xml) = fs::read_to_string(pkg_dir.join("AppxManifest.xml"))
        {
            let list = parse_appx_manifest_locales(&xml);
            if !list.is_empty() {
                return list;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let res_dir = install_dir.join("Contents/Resources");
        if let Ok(entries) = fs::read_dir(&res_dir) {
            let mut list = Vec::new();
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir()
                    && p.extension().and_then(|e| e.to_str()) == Some("lproj")
                    && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                {
                    let norm = if stem == "en" { "en-US" } else { stem };
                    if !list.iter().any(|x| x == norm) {
                        list.push(norm.to_owned());
                    }
                }
            }
            list.sort();
            if !list.is_empty() {
                return list;
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = install_dir;

    FALLBACK_LOCALES.iter().map(|s| (*s).to_owned()).collect()
}

pub fn claude_config_json_paths() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        vec![
            home.join("Library/Application Support/Claude-3p/config.json"),
            home.join("Library/Application Support/Claude/config.json"),
        ]
    }
    #[cfg(not(target_os = "macos"))]
    {
        let local = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
        let roaming = dirs::config_dir().unwrap_or_else(|| local.clone());
        vec![
            local.join("Claude-3p").join("config.json"),
            local.join("Claude").join("config.json"),
            local
                .join("Packages")
                .join("Claude_pzs8sxrjxfjjc")
                .join("LocalCache")
                .join("Roaming")
                .join("Claude")
                .join("config.json"),
            roaming.join("Claude").join("config.json"),
        ]
    }
}

pub fn read_current_claude_locale() -> Option<String> {
    for p in claude_config_json_paths() {
        if let Ok(text) = fs::read_to_string(&p)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(loc) = val.get("locale").and_then(|v| v.as_str())
            && !loc.trim().is_empty()
        {
            return Some(loc.to_owned());
        }
    }
    None
}

fn update_chromium_preferences_locale(user_data_dir: &Path, locale: Option<&str>) {
    let pref_path = user_data_dir.join("Preferences");
    if !pref_path.is_file() {
        return;
    }
    let Ok(text) = fs::read_to_string(&pref_path) else {
        return;
    };
    let Ok(mut root) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    let Some(obj) = root.as_object_mut() else {
        return;
    };
    if let Some(loc) = locale {
        let base = loc.split('-').next().unwrap_or(loc);
        let accept = if base == loc {
            loc.to_owned()
        } else {
            format!("{loc},{base}")
        };
        let intl_entry = obj
            .entry("intl")
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if let Some(intl_obj) = intl_entry.as_object_mut() {
            intl_obj.insert(
                "accept_languages".into(),
                serde_json::Value::String(accept),
            );
        }
    } else if let Some(intl_obj) = obj.get_mut("intl").and_then(|v| v.as_object_mut()) {
        intl_obj.remove("accept_languages");
    }
    if let Ok(serialized) = serde_json::to_string(&root) {
        let _ = fs::write(&pref_path, serialized);
    }
}

pub fn apply_claude_locale(locale: &str) -> ForgeResult<Vec<String>> {
    let mut updated = Vec::new();
    let candidates = claude_config_json_paths();

    for p in &candidates {
        let dir_exists = p.parent().is_some_and(|d| d.is_dir());
        let is_3p_cfg = p.to_string_lossy().contains("Claude-3p");
        if !p.is_file() && !(is_3p_cfg && dir_exists) {
            continue;
        }
        let mut obj = if p.is_file() {
            let text = fs::read_to_string(p)?;
            serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default()
        } else {
            serde_json::Map::new()
        };
        obj.insert(
            "locale".to_owned(),
            serde_json::Value::String(locale.to_owned()),
        );
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
            let _ = fs::write(parent.join("claudeforge-locale.txt"), locale.as_bytes());
            update_chromium_preferences_locale(parent, Some(locale));
        }
        fs::write(p, serde_json::to_string_pretty(&serde_json::Value::Object(obj))?)?;
        updated.push(p.display().to_string());
    }

    if updated.is_empty()
        && let Some(first) = candidates.first()
    {
        if let Some(parent) = first.parent() {
            fs::create_dir_all(parent)?;
            let _ = fs::write(parent.join("claudeforge-locale.txt"), locale.as_bytes());
            update_chromium_preferences_locale(parent, Some(locale));
        }
        let mut obj = serde_json::Map::new();
        obj.insert(
            "locale".to_owned(),
            serde_json::Value::String(locale.to_owned()),
        );
        fs::write(
            first,
            serde_json::to_string_pretty(&serde_json::Value::Object(obj))?,
        )?;
        updated.push(first.display().to_string());
    }

    Ok(updated)
}

pub fn clear_claude_locale_lock() -> ForgeResult<()> {
    for p in claude_config_json_paths() {
        if let Some(parent) = p.parent() {
            let lock_file = parent.join("claudeforge-locale.txt");
            if lock_file.is_file() {
                let _ = fs::remove_file(lock_file);
            }
            update_chromium_preferences_locale(parent, None);
        }
    }
    Ok(())
}

pub const ANTHROPIC_TEAM_ID: &str = "Q6L2SF6YDW";

/// Parse `codesign -dvv <bundle>` output into structured signing identity metadata.
pub fn parse_codesign_dvv_output(target_path: &str, output: &str) -> MacosCodeSignInfo {
    let mut identifier = None;
    let mut team_identifier = None;
    let mut signature_raw = None;
    let mut authorities = Vec::new();
    let mut cdhash = None;
    let mut not_signed = false;

    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.contains("code object is not signed at all") {
            not_signed = true;
            continue;
        }
        if let Some(val) = line.strip_prefix("Identifier=") {
            let v = val.trim();
            if !v.is_empty() {
                identifier = Some(v.to_owned());
            }
        } else if let Some(val) = line.strip_prefix("TeamIdentifier=") {
            let v = val.trim();
            if !v.is_empty() {
                team_identifier = Some(v.to_owned());
            }
        } else if let Some(val) = line.strip_prefix("Signature=") {
            signature_raw = Some(val.trim().to_ascii_lowercase());
        } else if let Some(val) = line.strip_prefix("Authority=") {
            let v = val.trim();
            if !v.is_empty() {
                authorities.push(v.to_owned());
            }
        } else if let Some(val) = line.strip_prefix("CDHash=") {
            let v = val.trim();
            if !v.is_empty() {
                cdhash = Some(v.to_owned());
            }
        }
    }

    let is_adhoc = signature_raw.as_deref() == Some("adhoc");
    let team_is_set = team_identifier
        .as_deref()
        .is_some_and(|t| !t.eq_ignore_ascii_case("not set") && !t.is_empty());

    let signature_kind = if not_signed {
        "unsigned"
    } else if team_identifier.as_deref() == Some(ANTHROPIC_TEAM_ID) {
        "official_anthropic"
    } else if is_adhoc {
        "adhoc"
    } else if !authorities.is_empty() && team_is_set {
        "developer_id"
    } else if !authorities.is_empty() {
        "self_signed"
    } else {
        "unknown"
    }
    .to_owned();

    let id_disp = identifier.as_deref().unwrap_or("-");
    let team_disp = team_identifier.as_deref().unwrap_or("-");
    let cdhash_short = cdhash
        .as_deref()
        .map(|h| &h[..h.len().min(12)])
        .unwrap_or("-");
    let summary = match signature_kind.as_str() {
        "official_anthropic" => format!(
            "Anthropic 官方签名 (Identifier={id_disp}, Team={team_disp})"
        ),
        "adhoc" => format!(
            "ad-hoc 重签 (Identifier={id_disp}, Team={team_disp}, CDHash={cdhash_short})"
        ),
        "developer_id" | "self_signed" => {
            let auth = authorities.first().map(String::as_str).unwrap_or("-");
            format!(
                "自定义证书签名 ({signature_kind}: {auth}, Identifier={id_disp}, Team={team_disp}, CDHash={cdhash_short})"
            )
        }
        "unsigned" => "未签名 (unsigned)".into(),
        _ => format!("未知签名 (Identifier={id_disp}, Team={team_disp})"),
    };

    MacosCodeSignInfo {
        target_path: target_path.to_owned(),
        identifier,
        team_identifier,
        signature_kind,
        authorities,
        cdhash,
        summary,
    }
}

/// Parse `ps -axo pid=,comm=` output for running main `Claude.app` bundles (including nested Magpie copies).
pub fn parse_macos_running_claude_apps(ps_output: &str) -> Vec<RunningAppBundle> {
    let mut found = Vec::new();
    let suffix = "/Contents/MacOS/Claude";
    for raw_line in ps_output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let Some(pid_str) = parts.next() else {
            continue;
        };
        let Ok(pid) = pid_str.trim().parse::<u32>() else {
            continue;
        };
        let Some(exec_raw) = parts.next() else {
            continue;
        };
        let exec_path = exec_raw.trim();
        let Some(bundle_root) = exec_path.strip_suffix(suffix) else {
            continue;
        };
        if !bundle_root.ends_with("/Claude.app") && bundle_root != "Claude.app" {
            continue;
        }
        if found
            .iter()
            .any(|x: &RunningAppBundle| x.pid == pid && x.bundle_path == bundle_root)
        {
            continue;
        }
        found.push(RunningAppBundle {
            pid,
            bundle_path: bundle_root.to_owned(),
            executable_path: exec_path.to_owned(),
            code_sign: None,
        });
    }
    found
}

/// Warn before macOS re-signing whenever the signing identity (or ad-hoc CDHash) will change,
/// breaking existing macOS Accessibility / Screen Recording `csreq` grants.
pub fn describe_macos_resign_identity_warning(
    current: Option<&MacosCodeSignInfo>,
    configured_identity: Option<&str>,
) -> Option<String> {
    let custom_id = configured_identity
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "-");
    let target_desc = match custom_id {
        Some(id) => format!("自定义证书 `{id}`"),
        None => "ad-hoc (`-`, TeamIdentifier=not set)".to_owned(),
    };

    match current {
        Some(info) if info.signature_kind == "official_anthropic" => Some(format!(
            "当前目标 `{}` 为 Anthropic 官方签名（TeamIdentifier={ANTHROPIC_TEAM_ID}）；使用 {target_desc} 重签后签名身份与 csreq 条件将发生变化，官方版已有的 macOS 辅助功能 / 录屏授权将不再适用（不会自动沿用，也不会自动重置 TCC）。构建完成后需在系统设置中移除旧的 Claude 授权并重新添加实际运行的 .app 后以实际截图验收。",
            info.target_path
        )),
        Some(info) if info.signature_kind == "adhoc" && custom_id.is_none() => Some(format!(
            "当前目标 `{}` 为 ad-hoc 签名；再次 ad-hoc 重签会生成新的 CDHash，先前绑定的 macOS 辅助功能授权可能失效并需在系统设置中移除旧条目后重新添加。",
            info.target_path
        )),
        Some(info) => Some(format!(
            "当前目标 `{}` 将使用 {target_desc} 重签（原签名: {}）；若签名身份或证书链发生变化，已有 macOS 辅助功能授权可能失效，完成后请以实际截图验收。",
            info.target_path, info.summary
        )),
        None => Some(format!(
            "即将使用 {target_desc} 重签 macOS Claude.app；重签会改变原签名身份（csreq），不能沿用 Anthropic 官方版的辅助功能 / 录屏授权。"
        )),
    }
}

/// Inspect the code signature of a macOS `.app` bundle via `codesign -dvv` (zero TCC access).
pub fn inspect_macos_code_sign(app_path: &Path) -> Option<MacosCodeSignInfo> {
    #[cfg(target_os = "macos")]
    {
        if !app_path.exists() {
            return None;
        }
        let out = Command::new("codesign")
            .args(["-dvv"])
            .arg(app_path)
            .output()
            .ok()?;
        let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
        if !out.stderr.is_empty() {
            combined.push('\n');
            combined.push_str(&String::from_utf8_lossy(&out.stderr));
        }
        if combined.trim().is_empty() {
            return None;
        }
        Some(parse_codesign_dvv_output(
            &app_path.display().to_string(),
            &combined,
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app_path;
        None
    }
}

/// Detect running `Claude.app` main processes (including Magpie-embedded `Contents/Helpers/Claude.app`) via `ps`.
pub fn detect_running_macos_claude_apps() -> Vec<RunningAppBundle> {
    #[cfg(target_os = "macos")]
    {
        let Ok(out) = Command::new("ps").args(["-axo", "pid=,comm="]).output() else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut apps = parse_macos_running_claude_apps(&text);
        for app in &mut apps {
            app.code_sign = inspect_macos_code_sign(Path::new(&app.bundle_path));
        }
        apps
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

pub fn diagnose_environment(cfg: &ForgeConfig, recipe: &RecipeManifest) -> EnvironmentDiagnosis {
    let install_dir = default_install_dir(cfg);
    let (asar_path, exe_path) = resolve_asar_and_exe(&install_dir);
    let asar_exists = asar_path.is_file();
    let installed_version = detect_installed_version(&install_dir);
    let is_patched = if asar_exists {
        detect_asar_patched(&asar_path, recipe)
    } else {
        false
    };
    let developer_mode_enabled = check_windows_developer_mode();
    let declared_locales = detect_declared_locales(&install_dir);
    let current_claude_locale = read_current_claude_locale();
    let log_verify = verify_main_logs();
    let target_code_sign = inspect_macos_code_sign(&install_dir);
    let running_apps = detect_running_macos_claude_apps();

    let mut checks = vec![
        DiagItem {
            key: "install_dir".into(),
            label: "目标 Claude 安装路径".into(),
            ok: asar_exists,
            status: if asar_exists { "ok" } else { "warn" }.into(),
            detail: if asar_exists {
                format!("已就绪: {}", install_dir.display())
            } else {
                format!("未检测到 app.asar: {}", asar_path.display())
            },
        },
        DiagItem {
            key: "patch_status".into(),
            label: "CU/BU 补丁状态".into(),
            ok: is_patched,
            status: if is_patched { "ok" } else { "warn" }.into(),
            detail: if is_patched {
                "补丁已生效（仅代表 3p CU/BU 开关已写入 app.asar，不代表系统权限已授权）".into()
            } else if asar_exists {
                "原版未打补丁".into()
            } else {
                "待部署安装包".into()
            },
        },
    ];

    if let Some(dev_mode) = developer_mode_enabled {
        checks.push(DiagItem {
            key: "developer_mode".into(),
            label: "Windows 开发者模式".into(),
            ok: dev_mode,
            status: if dev_mode { "ok" } else { "warn" }.into(),
            detail: if dev_mode {
                "已开启（支持松散 MSIX 注册）".into()
            } else {
                "未开启（首次松散注册前请在设置 → 开发者选项中开启）".into()
            },
        });
    }

    checks.push(DiagItem {
        key: "log_verify".into(),
        label: "运行日志验收（补丁门控）".into(),
        ok: log_verify.chicago_enabled,
        status: if log_verify.chicago_enabled {
            "ok"
        } else {
            "unverified"
        }
        .into(),
        detail: log_verify.summary.clone(),
    });

    if cfg!(target_os = "macos") {
        let (sign_ok, sign_status, sign_detail) = match &target_code_sign {
            Some(info) if info.signature_kind == "official_anthropic" => (
                true,
                "ok".to_owned(),
                format!("{} -> {}", install_dir.display(), info.summary),
            ),
            Some(info) => (
                false,
                "warn".to_owned(),
                format!(
                    "{} -> {}（签名身份已变更，无法沿用 Anthropic 官方 {ANTHROPIC_TEAM_ID} 的辅助功能授权）",
                    install_dir.display(),
                    info.summary
                ),
            ),
            None => (
                false,
                "unverified".to_owned(),
                format!("未获取到目标签名信息: {}", install_dir.display()),
            ),
        };
        checks.push(DiagItem {
            key: "macos_target_sign".into(),
            label: "目标 App 签名身份".into(),
            ok: sign_ok,
            status: sign_status,
            detail: sign_detail,
        });

        let norm_target = install_dir.to_string_lossy().trim_end_matches('/').to_owned();
        let (run_ok, run_status, run_detail) = if running_apps.is_empty() {
            (
                false,
                "unverified".to_owned(),
                "当前未检测到运行中的 Claude 进程（启动目标 App 或 Magpie 后刷新可核对实际运行副本）".into(),
            )
        } else {
            let mismatch = running_apps
                .iter()
                .any(|a| a.bundle_path.trim_end_matches('/') != norm_target);
            let lines: Vec<String> = running_apps
                .iter()
                .map(|a| {
                    let s = a
                        .code_sign
                        .as_ref()
                        .map(|c| c.summary.as_str())
                        .unwrap_or("签名未知");
                    format!("PID {} · {} ({s})", a.pid, a.bundle_path)
                })
                .collect();
            if mismatch {
                (
                    false,
                    "warn".to_owned(),
                    format!(
                        "检测到运行副本与目标路径 {} 不一致（如 Magpie 内嵌副本）: {} — 授权必须授予实际运行的 .app",
                        install_dir.display(),
                        lines.join(" | ")
                    ),
                )
            } else {
                (true, "ok".to_owned(), lines.join(" | "))
            }
        };
        checks.push(DiagItem {
            key: "macos_running_copy".into(),
            label: "实际运行副本与签名".into(),
            ok: run_ok,
            status: run_status,
            detail: run_detail,
        });

        checks.push(DiagItem {
            key: "macos_accessibility".into(),
            label: "系统辅助功能授权（目标 Claude 进程）".into(),
            ok: false,
            status: "unverified".into(),
            detail: "未验证（常规诊断不读取 TCC.db、不要求完全磁盘访问，也不以 ClaudeForge/CLI 自身权限代表 Claude；重签后会因 csreq 不匹配导致原授权失效，请在目标副本内实际发起 Computer Use 截图确认，若提示未授权请移除旧 Claude 条目并重新添加实际运行的 .app）".into(),
        });
    }

    EnvironmentDiagnosis {
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        install_dir: install_dir.display().to_string(),
        asar_path: asar_path.display().to_string(),
        exe_path: exe_path.map(|p| p.display().to_string()),
        installed_version,
        asar_exists,
        is_patched,
        developer_mode_enabled,
        declared_locales,
        current_claude_locale,
        target_code_sign,
        running_apps,
        checks,
        log_verify,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_version_from_package_full_name() {
        assert_eq!(
            parse_version_from_package_full_name("Claude_4.16336.0.0_x64__pzs8sxrjxfjjc").as_deref(),
            Some("4.16336.0.0")
        );
        assert_eq!(parse_version_from_package_full_name("OtherApp_1.0.0.0_x64"), None);
    }

    #[test]
    fn parses_declared_locales_from_appx_manifest() {
        let xml = r#"
        <Resources>
          <Resource Language="en-US" />
          <Resource Language="de-DE" />
          <Resource Language="ja-JP" />
          <Resource Language="en-US" />
          <Resource uap:Scale="200" />
        </Resources>
        "#;
        assert_eq!(
            parse_appx_manifest_locales(xml),
            vec!["en-US", "de-DE", "ja-JP"]
        );
    }

    #[test]
    fn decodes_msix_opc_percent_paths() {
        assert_eq!(
            decode_opc_percent_path(
                "app/resources/app.asar.unpacked/node_modules/%40ant/claude-native/claude-native-binding.node"
            ),
            Some(PathBuf::from(
                "app/resources/app.asar.unpacked/node_modules/@ant/claude-native/claude-native-binding.node"
            ))
        );
        assert_eq!(
            decode_opc_percent_path("app/resources/TrayIconTemplate%402x.png"),
            Some(PathBuf::from("app/resources/TrayIconTemplate@2x.png"))
        );
        assert_eq!(decode_opc_percent_path("../evil.dll"), None);
        assert_eq!(decode_opc_percent_path("a/%2e%2e/evil.dll"), None);
    }

    #[test]
    fn resilient_clean_and_write_bytes_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "claudeforge-resilient-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("app").join("resources")).unwrap();
        let target = dir.join("app").join("resources").join("cowork-svc.exe");
        write_bytes_resilient(&target, b"svc-v1").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"svc-v1");

        // Writing stale .cfold.* cleanup + layout cleanup works cleanly
        fs::write(dir.join("app").join("resources").join("cowork-svc.exe.cfold.1"), b"old").unwrap();
        clean_loose_install_layout(&dir).unwrap();
        assert!(!dir.join("app").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn computes_electron_asar_integrity_digest_sorted_by_key() {
        let dir = std::env::temp_dir().join(format!("claudeforge-plist-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let plist_path = dir.join("Info.plist");
        let app_hash = "1111111111111111111111111111111111111111111111111111111111111111";
        let ion_hash = "2222222222222222222222222222222222222222222222222222222222222222";

        // Deliberately write ion-dist.asar before app.asar to confirm key sorting.
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>ElectronAsarIntegrity</key>
  <dict>
    <key>Resources/ion-dist.asar</key>
    <dict>
      <key>algorithm</key>
      <string>SHA256</string>
      <key>hash</key>
      <string>{ion_hash}</string>
    </dict>
    <key>Resources/app.asar</key>
    <dict>
      <key>algorithm</key>
      <string>SHA256</string>
      <key>hash</key>
      <string>{app_hash}</string>
    </dict>
  </dict>
</dict>
</plist>
"#
        );
        fs::write(&plist_path, xml).unwrap();

        let digest = compute_electron_asar_integrity_digest(&plist_path)
            .unwrap()
            .unwrap();
        let expected_payload = format!(
            "Resources/app.asarSHA256{app_hash}Resources/ion-dist.asarSHA256{ion_hash}"
        );
        let expected: [u8; 32] = Sha256::digest(expected_payload.as_bytes()).into();
        assert_eq!(digest, expected);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn patches_universal_electron_framework_slices_and_restores_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "claudeforge-ef-integrity-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let contents = dir.join("Contents");
        let fw_dir = contents
            .join("Frameworks")
            .join("Electron Framework.framework")
            .join("Versions")
            .join("A");
        fs::create_dir_all(&fw_dir).unwrap();

        let orig_hash = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let patched_hash = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let ion_hash = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

        let plist_path = contents.join("Info.plist");
        let make_plist = |h: &str| {
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>ElectronAsarIntegrity</key>
  <dict>
    <key>Resources/app.asar</key>
    <dict>
      <key>algorithm</key>
      <string>SHA256</string>
      <key>hash</key>
      <string>{h}</string>
    </dict>
    <key>Resources/ion-dist.asar</key>
    <dict>
      <key>algorithm</key>
      <string>SHA256</string>
      <key>hash</key>
      <string>{ion_hash}</string>
    </dict>
  </dict>
</dict>
</plist>
"#
            )
        };
        fs::write(&plist_path, make_plist(orig_hash)).unwrap();
        let orig_digest = compute_electron_asar_integrity_digest(&plist_path)
            .unwrap()
            .unwrap();

        // Build mock universal Mach-O binary containing 2 slices (x86_64 + arm64).
        let fw_path = fw_dir.join("Electron Framework");
        let mut fw_bytes = Vec::new();
        fw_bytes.extend_from_slice(b"SLICE_X86_64_PAD");
        fw_bytes.extend_from_slice(ELECTRON_ASAR_INTEGRITY_SENTINEL);
        fw_bytes.extend_from_slice(&[0x01, 0x01]);
        fw_bytes.extend_from_slice(&orig_digest);
        fw_bytes.extend_from_slice(b"SLICE_ARM64_PAD");
        fw_bytes.extend_from_slice(ELECTRON_ASAR_INTEGRITY_SENTINEL);
        fw_bytes.extend_from_slice(&[0x01, 0x01]);
        fw_bytes.extend_from_slice(&orig_digest);
        fw_bytes.extend_from_slice(b"TAIL");
        fs::write(&fw_path, &fw_bytes).unwrap();

        // Re-patch works even if caller passes a mismatched old_hash fallback.
        let hits = sync_macos_info_plist_asar_hash(&plist_path, "0000", patched_hash).unwrap();
        assert_eq!(hits, 1);
        let new_digest = compute_electron_asar_integrity_digest(&plist_path)
            .unwrap()
            .unwrap();
        assert_ne!(new_digest, orig_digest);

        let updated_slices = sync_macos_electron_framework_integrity(&dir).unwrap();
        assert_eq!(updated_slices, 2);

        let updated_fw = fs::read(&fw_path).unwrap();
        let pos1 = memchr::memmem::find(&updated_fw, ELECTRON_ASAR_INTEGRITY_SENTINEL).unwrap();
        let pos2 = pos1
            + 32
            + memchr::memmem::find(&updated_fw[pos1 + 32..], ELECTRON_ASAR_INTEGRITY_SENTINEL)
                .unwrap();
        assert_eq!(&updated_fw[pos1 + 34..pos1 + 66], &new_digest);
        assert_eq!(&updated_fw[pos2 + 34..pos2 + 66], &new_digest);

        // Restore back to original hash -> both slices must match orig_digest byte-for-byte.
        sync_macos_info_plist_asar_hash(&plist_path, patched_hash, orig_hash).unwrap();
        let restored_slices = sync_macos_electron_framework_integrity(&dir).unwrap();
        assert_eq!(restored_slices, 2);
        let restored_fw = fs::read(&fw_path).unwrap();
        assert_eq!(restored_fw, fw_bytes);

        // Older Electron Framework without sentinel returns 0 cleanly.
        let legacy_fw = dir.join("LegacyFramework");
        fs::write(&legacy_fw, b"NO_SENTINEL_HERE").unwrap();
        assert_eq!(
            patch_electron_framework_asar_integrity(&legacy_fw, &new_digest).unwrap(),
            0
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_codesign_dvv_official_adhoc_and_self_signed() {
        let official = "\
Executable=/Applications/Claude.app/Contents/MacOS/Claude
Identifier=com.anthropic.claudefordesktop
Authority=Developer ID Application: Anthropic PBC (Q6L2SF6YDW)
TeamIdentifier=Q6L2SF6YDW
CDHash=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
";
        let o = parse_codesign_dvv_output("/Applications/Claude.app", official);
        assert_eq!(o.signature_kind, "official_anthropic");
        assert_eq!(o.team_identifier.as_deref(), Some("Q6L2SF6YDW"));
        assert_eq!(o.identifier.as_deref(), Some("com.anthropic.claudefordesktop"));

        let adhoc = "\
Executable=/Applications/Claude Magpie.app/Contents/Helpers/Claude.app/Contents/MacOS/Claude
Identifier=com.anthropic.claudefordesktop
Signature=adhoc
TeamIdentifier=not set
CDHash=1234567890abcdef1234567890abcdef12345678
";
        let a = parse_codesign_dvv_output(
            "/Applications/Claude Magpie.app/Contents/Helpers/Claude.app",
            adhoc,
        );
        assert_eq!(a.signature_kind, "adhoc");
        assert_eq!(a.team_identifier.as_deref(), Some("not set"));
        assert!(a.summary.contains("ad-hoc"));

        let self_signed = "\
Identifier=com.anthropic.claudefordesktop
Authority=ClaudeForge Local Signer
TeamIdentifier=not set
CDHash=fedcba9876543210fedcba9876543210fedcba98
";
        let s = parse_codesign_dvv_output("/Applications/Claude.app", self_signed);
        assert_eq!(s.signature_kind, "self_signed");
        assert_eq!(s.authorities, vec!["ClaudeForge Local Signer"]);
    }

    #[test]
    fn parses_running_macos_claude_and_magpie_embedded_apps() {
        let ps = "\
  101 /Applications/Claude.app/Contents/MacOS/Claude
  102 /Applications/Claude.app/Contents/Frameworks/Claude Helper.app/Contents/MacOS/Claude Helper
  205 /Applications/Claude Magpie.app/Contents/Helpers/Claude.app/Contents/MacOS/Claude
  206 /Applications/Claude Magpie.app/Contents/MacOS/Claude Magpie
  309 /usr/libexec/PerfPowerServices
";
        let apps = parse_macos_running_claude_apps(ps);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].pid, 101);
        assert_eq!(apps[0].bundle_path, "/Applications/Claude.app");
        assert_eq!(apps[1].pid, 205);
        assert_eq!(
            apps[1].bundle_path,
            "/Applications/Claude Magpie.app/Contents/Helpers/Claude.app"
        );
    }

    #[test]
    fn warns_when_macos_resign_changes_identity_or_adhoc_cdhash() {
        let official = MacosCodeSignInfo {
            target_path: "/Applications/Claude.app".into(),
            identifier: Some("com.anthropic.claudefordesktop".into()),
            team_identifier: Some("Q6L2SF6YDW".into()),
            signature_kind: "official_anthropic".into(),
            authorities: vec!["Developer ID Application: Anthropic PBC (Q6L2SF6YDW)".into()],
            cdhash: Some("1111222233334444".into()),
            summary: "Anthropic 官方签名".into(),
        };
        let w1 = describe_macos_resign_identity_warning(Some(&official), None).unwrap();
        assert!(w1.contains("Q6L2SF6YDW"));
        assert!(w1.contains("不再适用"));

        let adhoc = MacosCodeSignInfo {
            target_path: "/Applications/Claude Magpie.app/Contents/Helpers/Claude.app".into(),
            identifier: Some("com.anthropic.claudefordesktop".into()),
            team_identifier: Some("not set".into()),
            signature_kind: "adhoc".into(),
            authorities: Vec::new(),
            cdhash: Some("abcdef123456".into()),
            summary: "ad-hoc".into(),
        };
        let w2 = describe_macos_resign_identity_warning(Some(&adhoc), None).unwrap();
        assert!(w2.contains("CDHash"));
    }
}
