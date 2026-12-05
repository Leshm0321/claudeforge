use crate::asar::sha256_hex;
use crate::error::{ForgeError, ForgeResult};
use crate::recipe::ReleaseEndpoints;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfficialReleaseInfo {
    pub platform: String,
    pub arch: String,
    pub version: String,
    pub download_url: String,
    pub filename: String,
    pub sha256: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseCatalogItem {
    pub version: String,
    pub channel: String,
    pub channel_label: String,
    pub pub_date: Option<String>,
    pub download_url: Option<String>,
    pub filename: Option<String>,
    pub sha256: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadResult {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub cached: bool,
}

pub fn current_platform_arch() -> (&'static str, &'static str) {
    let os = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    let arch = std::env::consts::ARCH;
    (os, arch)
}

fn build_http_agent(
    proxy: Option<&str>,
    max_redirects: u32,
    is_download: bool,
) -> ForgeResult<ureq::Agent> {
    let tls = Arc::new(native_tls::TlsConnector::new()?);
    let mut builder = ureq::AgentBuilder::new()
        .tls_connector(tls)
        .user_agent("ClaudeForge/0.1 (Desktop Release Resolver)")
        .redirects(max_redirects);

    if is_download {
        builder = builder
            .timeout_connect(Duration::from_secs(30))
            .timeout_read(Duration::from_secs(90));
    } else {
        builder = builder.timeout(Duration::from_secs(30));
    }

    if let Some(p) = proxy
        && !p.trim().is_empty()
    {
        builder = builder.proxy(ureq::Proxy::new(p)?);
    }
    Ok(builder.build())
}

/// Check Anthropic's official release channels (MSIX redirect on Windows, RELEASES.json on macOS).
pub fn resolve_latest_release(
    endpoints: &ReleaseEndpoints,
    proxy: Option<&str>,
) -> ForgeResult<OfficialReleaseInfo> {
    let (os, arch) = current_platform_arch();

    if os == "windows" {
        let redirect_url = if arch == "aarch64" {
            endpoints
                .windows_arm64_msix_redirect
                .as_deref()
                .unwrap_or("https://claude.ai/api/desktop/win32/arm64/msix/latest/redirect")
        } else {
            endpoints
                .windows_msix_redirect
                .as_deref()
                .unwrap_or("https://claude.ai/api/desktop/win32/x64/msix/latest/redirect")
        };

        // Channel A1: Official MSIX latest redirect (returns 307 Location -> downloads.claude.ai/.../Claude-*.msix)
        let no_redir = build_http_agent(proxy, 0, false)?;
        if let Ok(resp) = no_redir.get(redirect_url).call()
            && (301..=308).contains(&resp.status())
            && let Some(location) = resp.header("location")
        {
            let location = location.trim().to_owned();
            let filename = location
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("Claude.msix")
                .to_owned();
            let version = extract_version_from_url(&location).unwrap_or_else(|| "latest".into());
            return Ok(OfficialReleaseInfo {
                platform: os.to_owned(),
                arch: arch.to_owned(),
                version,
                download_url: location,
                filename,
                sha256: None,
                source: redirect_url.to_owned(),
            });
        }

        // Channel A2: Fallback to RELEASES.json if present
        let agent = build_http_agent(proxy, 5, false)?;
        if let Ok(resp) = agent.get(&endpoints.windows_msix_feed).call()
            && let Ok(json) = resp.into_json::<Value>()
            && let Some(parsed) = parse_releases_json(&json, os, arch, &endpoints.windows_msix_feed)
        {
            return Ok(parsed);
        }
    } else {
        // macOS: official RELEASES.json feed
        let agent = build_http_agent(proxy, 5, false)?;
        if let Ok(resp) = agent.get(&endpoints.macos_feed).call()
            && let Ok(json) = resp.into_json::<Value>()
            && let Some(parsed) = parse_releases_json(&json, os, arch, &endpoints.macos_feed)
        {
            return Ok(parsed);
        }
    }

    // Channel B: Inspect HEAD redirect on official direct download URL
    let agent = build_http_agent(proxy, 5, false)?;
    let direct_url = match os {
        "macos" => &endpoints.macos_universal,
        _ => &endpoints.windows_x64,
    };
    let resp = agent.head(direct_url).call()?;
    let final_url = resp.get_url().to_owned();
    let etag = resp.header("etag").map(|s| s.trim_matches('"').to_owned());

    let filename = final_url
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(if os == "macos" {
            "Claude.dmg"
        } else {
            "Claude.msix"
        })
        .to_owned();

    let version = extract_version_from_url(&final_url)
        .or_else(|| etag.clone().map(|e| format!("etag-{}", &e[..e.len().min(12)])))
        .unwrap_or_else(|| "latest".to_owned());

    Ok(OfficialReleaseInfo {
        platform: os.to_owned(),
        arch: arch.to_owned(),
        version,
        download_url: final_url,
        filename,
        sha256: None,
        source: "official-direct-head".to_owned(),
    })
}

fn parse_releases_json(
    json: &Value,
    os: &str,
    arch: &str,
    feed_url: &str,
) -> Option<OfficialReleaseInfo> {
    let version = json
        .get("currentRelease")
        .or_else(|| json.get("version"))
        .and_then(Value::as_str)?
        .to_owned();

    let mut download_url = json
        .get("url")
        .and_then(Value::as_str)
        .map(str::to_owned);

    if download_url.is_none()
        && let Some(arr) = json.get("releases").and_then(Value::as_array)
    {
        for item in arr {
            if item.get("version").and_then(Value::as_str) == Some(version.as_str()) {
                if let Some(u) = item
                    .get("updateTo")
                    .and_then(|u| u.get("url"))
                    .and_then(Value::as_str)
                    .or_else(|| item.get("url").and_then(Value::as_str))
                {
                    download_url = Some(u.to_owned());
                    break;
                }
            }
        }
    }

    let download_url = download_url?;
    let filename = download_url
        .rsplit('/')
        .next()
        .unwrap_or("Claude-installer")
        .to_owned();

    Some(OfficialReleaseInfo {
        platform: os.to_owned(),
        arch: arch.to_owned(),
        version,
        download_url,
        filename,
        sha256: None,
        source: feed_url.to_owned(),
    })
}

fn extract_version_from_url(url: &str) -> Option<String> {
    let rx = fancy_regex::Regex::new(r"(\d+\.\d+\.\d+(?:\.\d+)?)").ok()?;
    let caps = rx.captures(url).ok()??;
    Some(caps.get(1)?.as_str().to_owned())
}

const CHANNEL_LATEST_UUID: &str = "77a14fc4-808e-4345-ac3e-090be671bf94";
const CHANNEL_STAGGERED_UUID: &str = "51760d71-67e2-4366-9bf5-4221cda21f61";
const PROBE_DEVICE_ID: &str = "00000000-0000-4000-8000-000000000001";
const WINGET_CLAUDE_CONTENTS_API: &str =
    "https://api.github.com/repos/microsoft/winget-pkgs/contents/manifests/a/Anthropic/Claude";

pub fn compare_semver_desc(a: &str, b: &str) -> std::cmp::Ordering {
    let parse_parts = |s: &str| -> Vec<u64> {
        s.trim()
            .split('.')
            .map(|seg| seg.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let pa = parse_parts(a);
    let pb = parse_parts(b);
    let max_len = pa.len().max(pb.len());
    for i in 0..max_len {
        let va = *pa.get(i).unwrap_or(&0);
        let vb = *pb.get(i).unwrap_or(&0);
        let ord = vb.cmp(&va);
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    b.cmp(a)
}

fn normalized_version_match(a: &str, b: &str) -> bool {
    let a = a.trim();
    let b = b.trim();
    if a == b {
        return true;
    }
    let strip_trailing_zero = |s: &str| -> String {
        let mut parts: Vec<&str> = s.split('.').collect();
        while parts.len() > 3 && parts.last() == Some(&"0") {
            parts.pop();
        }
        parts.join(".")
    };
    strip_trailing_zero(a) == strip_trailing_zero(b)
}

fn channel_display_label(channel: &str) -> &'static str {
    match channel {
        "latest" => "最新预览 (Latest)",
        "stable" => "官方稳定 (Stable)",
        "staggered" => "保守通道 (Staggered)",
        _ => "历史版本",
    }
}

fn query_official_channel(
    os: &str,
    arch: &str,
    channel: &str,
    channel_uuid: Option<&str>,
    proxy: Option<&str>,
) -> Option<ReleaseCatalogItem> {
    let (plat, arch_seg, updater) = if os == "macos" {
        ("darwin", "universal", "squirrel")
    } else if os == "windows" {
        (
            "win32",
            if arch == "aarch64" { "arm64" } else { "x64" },
            "msix",
        )
    } else {
        return None;
    };

    let mut url = format!(
        "https://releases.claude.com/api/desktop/{plat}/{arch_seg}/{updater}/update?version=0.0.1&device_id={PROBE_DEVICE_ID}"
    );
    if let Some(uuid) = channel_uuid {
        url.push_str("&channelUuid=");
        url.push_str(uuid);
    }

    let agent = build_http_agent(proxy, 5, false).ok()?;
    let resp = agent.get(&url).call().ok()?;
    if resp.status() != 200 {
        return None;
    }
    let json: Value = resp.into_json().ok()?;
    let releases = json.get("releases")?.as_array()?;
    let first = releases.first()?;
    let update_to = first.get("updateTo");

    let version = first
        .get("version")
        .and_then(Value::as_str)
        .or_else(|| json.get("currentRelease").and_then(Value::as_str))?
        .trim()
        .to_owned();
    if version.is_empty() || version == "0.0.1" {
        return None;
    }

    let download_url = update_to
        .and_then(|u| u.get("url"))
        .and_then(Value::as_str)
        .or_else(|| first.get("url").and_then(Value::as_str))
        .map(|s| s.trim().to_owned())?;
    let filename = download_url
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let pub_date = update_to
        .and_then(|u| u.get("pub_date"))
        .and_then(Value::as_str)
        .map(|s| s.chars().take(10).collect::<String>())
        .filter(|s| !s.is_empty());

    Some(ReleaseCatalogItem {
        version,
        channel: channel.to_owned(),
        channel_label: channel_display_label(channel).to_owned(),
        pub_date,
        download_url: Some(download_url),
        filename,
        sha256: None,
        source: format!("releases.claude.com ({channel})"),
    })
}

fn fetch_winget_version_names(proxy: Option<&str>) -> Vec<String> {
    let Ok(agent) = build_http_agent(proxy, 5, false) else {
        return Vec::new();
    };
    let Ok(resp) = agent
        .get(WINGET_CLAUDE_CONTENTS_API)
        .set("Accept", "application/vnd.github+json")
        .call()
    else {
        return Vec::new();
    };
    let Ok(json) = resp.into_json::<Value>() else {
        return Vec::new();
    };
    let Some(arr) = json.as_array() else {
        return Vec::new();
    };
    let mut versions: Vec<String> = arr
        .iter()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("dir"))
        .filter_map(|item| item.get("name").and_then(Value::as_str))
        .filter(|name| {
            name.chars().next().is_some_and(|c| c.is_ascii_digit()) && name.contains('.')
        })
        .map(str::to_owned)
        .collect();
    versions.sort_by(|a, b| compare_semver_desc(a, b));
    versions.truncate(30);
    versions
}

/// Fetch official live channels (`Latest`, `Stable`, `Staggered`) and Windows archive versions.
pub fn list_official_releases(
    endpoints: &ReleaseEndpoints,
    proxy: Option<&str>,
) -> ForgeResult<Vec<ReleaseCatalogItem>> {
    let (os, arch) = current_platform_arch();
    let mut catalog = Vec::new();

    for (ch, uuid) in [
        ("latest", Some(CHANNEL_LATEST_UUID)),
        ("stable", None),
        ("staggered", Some(CHANNEL_STAGGERED_UUID)),
    ] {
        if let Some(item) = query_official_channel(os, arch, ch, uuid, proxy) {
            catalog.push(item);
        }
    }

    if os == "macos" {
        if let Ok(agent) = build_http_agent(proxy, 5, false)
            && let Ok(resp) = agent.get(&endpoints.macos_feed).call()
            && let Ok(json) = resp.into_json::<Value>()
            && let Some(parsed) = parse_releases_json(&json, os, arch, &endpoints.macos_feed)
            && !catalog
                .iter()
                .any(|c| c.channel == "stable" && normalized_version_match(&c.version, &parsed.version))
        {
            catalog.push(ReleaseCatalogItem {
                version: parsed.version,
                channel: "stable".into(),
                channel_label: channel_display_label("stable").into(),
                pub_date: None,
                download_url: Some(parsed.download_url),
                filename: Some(parsed.filename),
                sha256: parsed.sha256,
                source: parsed.source,
            });
        }
    }

    if catalog.is_empty()
        && let Ok(fallback) = resolve_latest_release(endpoints, proxy)
    {
        catalog.push(ReleaseCatalogItem {
            version: fallback.version,
            channel: "stable".into(),
            channel_label: channel_display_label("stable").into(),
            pub_date: None,
            download_url: Some(fallback.download_url),
            filename: Some(fallback.filename),
            sha256: fallback.sha256,
            source: fallback.source,
        });
    }

    if os == "windows" {
        let winget_versions = fetch_winget_version_names(proxy);
        for ver in winget_versions {
            if catalog
                .iter()
                .any(|c| normalized_version_match(&c.version, &ver))
            {
                continue;
            }
            catalog.push(ReleaseCatalogItem {
                version: ver,
                channel: "archive".into(),
                channel_label: channel_display_label("archive").into(),
                pub_date: None,
                download_url: None,
                filename: None,
                sha256: None,
                source: "winget-pkgs (Anthropic.Claude)".into(),
            });
        }
    }

    if catalog.is_empty() {
        return Err(ForgeError::Release(
            "无法从官方发布通道获取可用版本列表".into(),
        ));
    }

    Ok(catalog)
}

pub fn parse_winget_installer_yaml(
    yaml: &str,
    arch: &str,
    version: &str,
    source_url: &str,
) -> Option<OfficialReleaseInfo> {
    let target_arch = if arch == "aarch64" { "arm64" } else { "x64" };
    let normalized = yaml.replace("\r\n", "\n");
    let (_, installers_section) = normalized.split_once("\nInstallers:")?;

    struct Block {
        arch: Option<String>,
        installer_type: Option<String>,
        url: Option<String>,
        sha256: Option<String>,
    }

    let mut blocks = Vec::new();
    for raw_block in installers_section.split("\n- ") {
        let trimmed = raw_block.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut blk = Block {
            arch: None,
            installer_type: None,
            url: None,
            sha256: None,
        };
        for line in raw_block.lines() {
            let l = line.trim();
            if let Some(val) = l.strip_prefix("Architecture:") {
                blk.arch = Some(val.trim().to_ascii_lowercase());
            } else if let Some(val) = l.strip_prefix("InstallerType:") {
                blk.installer_type = Some(val.trim().to_ascii_lowercase());
            } else if let Some(val) = l.strip_prefix("InstallerUrl:") {
                blk.url = Some(val.trim().to_owned());
            } else if let Some(val) = l.strip_prefix("InstallerSha256:") {
                blk.sha256 = Some(val.trim().to_ascii_lowercase());
            }
        }
        blocks.push(blk);
    }

    let chosen = blocks
        .iter()
        .find(|b| {
            b.arch.as_deref() == Some(target_arch)
                && b.installer_type.as_deref() == Some("msix")
                && b.url.is_some()
        })
        .or_else(|| {
            blocks
                .iter()
                .find(|b| b.arch.as_deref() == Some(target_arch) && b.url.is_some())
        })?;

    let download_url = chosen.url.clone()?;
    let filename = download_url
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("Claude.msix")
        .to_owned();

    Some(OfficialReleaseInfo {
        platform: "windows".into(),
        arch: arch.to_owned(),
        version: version.to_owned(),
        download_url,
        filename,
        sha256: chosen.sha256.clone(),
        source: source_url.to_owned(),
    })
}

/// Resolve a specific official Claude Desktop version's download metadata.
pub fn resolve_release_by_version(
    version: &str,
    endpoints: &ReleaseEndpoints,
    proxy: Option<&str>,
) -> ForgeResult<OfficialReleaseInfo> {
    let requested = version.trim();
    if requested.is_empty() {
        return resolve_latest_release(endpoints, proxy);
    }

    let (os, arch) = current_platform_arch();

    // 1. Check live official channels first
    for (ch, uuid) in [
        ("latest", Some(CHANNEL_LATEST_UUID)),
        ("stable", None),
        ("staggered", Some(CHANNEL_STAGGERED_UUID)),
    ] {
        if let Some(item) = query_official_channel(os, arch, ch, uuid, proxy)
            && normalized_version_match(&item.version, requested)
            && let Some(download_url) = item.download_url
        {
            let filename = item
                .filename
                .unwrap_or_else(|| "Claude-installer".to_owned());
            return Ok(OfficialReleaseInfo {
                platform: os.to_owned(),
                arch: arch.to_owned(),
                version: item.version,
                download_url,
                filename,
                sha256: item.sha256,
                source: item.source,
            });
        }
    }

    if let Ok(latest) = resolve_latest_release(endpoints, proxy)
        && normalized_version_match(&latest.version, requested)
    {
        return Ok(latest);
    }

    // 2. On Windows, resolve historical official release URL & SHA-256 via winget-pkgs manifest
    if os == "windows" {
        let mut candidates = vec![requested.to_owned()];
        let parts: Vec<&str> = requested.split('.').collect();
        if parts.len() == 4 && parts[3] == "0" {
            candidates.push(parts[..3].join("."));
        } else if parts.len() == 3 {
            candidates.push(format!("{requested}.0"));
        }

        let agent = build_http_agent(proxy, 5, false)?;
        for cand in candidates {
            let yml_url = format!(
                "https://raw.githubusercontent.com/microsoft/winget-pkgs/master/manifests/a/Anthropic/Claude/{cand}/Anthropic.Claude.installer.yaml"
            );
            if let Ok(resp) = agent.get(&yml_url).call()
                && resp.status() == 200
                && let Ok(body) = resp.into_string()
                && let Some(info) = parse_winget_installer_yaml(&body, arch, &cand, &yml_url)
            {
                return Ok(info);
            }
        }
    }

    Err(ForgeError::Release(format!(
        "未找到官方版本 {requested} 的安装包下载地址"
    )))
}

/// Download an official release package into `cache_dir` using 64 KB streaming & incremental SHA-256.
pub fn download_release_with_progress<F>(
    release: &OfficialReleaseInfo,
    cache_dir: &Path,
    proxy: Option<&str>,
    mut on_progress: F,
) -> ForgeResult<DownloadResult>
where
    F: FnMut(u64, Option<u64>),
{
    fs::create_dir_all(cache_dir)?;
    let target_name = format!("{}-{}", release.version, release.filename);
    let target_path: PathBuf = cache_dir.join(target_name);

    if target_path.is_file() {
        let existing = fs::read(&target_path)?;
        let hash = sha256_hex(&existing);
        if release.sha256.as_deref().is_none_or(|e| e.eq_ignore_ascii_case(&hash)) {
            on_progress(existing.len() as u64, Some(existing.len() as u64));
            return Ok(DownloadResult {
                path: target_path.display().to_string(),
                bytes: existing.len() as u64,
                sha256: hash,
                cached: true,
            });
        }
    }

    let agent = build_http_agent(proxy, 5, true)?;
    let resp = agent.get(&release.download_url).call()?;
    let total_len = resp
        .header("content-length")
        .and_then(|s| s.parse::<u64>().ok());

    let tmp_path = target_path.with_extension("part");
    let mut file = fs::File::create(&tmp_path)?;
    let mut reader = resp.into_reader();
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_reported = 0u64;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;
        if downloaded - last_reported >= 5 * 1024 * 1024 {
            last_reported = downloaded;
            on_progress(downloaded, total_len);
        }
    }
    file.flush()?;
    drop(file);
    on_progress(downloaded, total_len);

    let hash = hex::encode(hasher.finalize());
    if let Some(expected) = &release.sha256
        && !expected.eq_ignore_ascii_case(&hash)
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(ForgeError::Release(format!(
            "downloaded file SHA-256 mismatch: expected {expected}, got {hash}"
        )));
    }

    fs::rename(&tmp_path, &target_path)?;
    Ok(DownloadResult {
        path: target_path.display().to_string(),
        bytes: downloaded,
        sha256: hash,
        cached: false,
    })
}

pub fn download_release(
    release: &OfficialReleaseInfo,
    cache_dir: &Path,
    proxy: Option<&str>,
) -> ForgeResult<DownloadResult> {
    download_release_with_progress(release, cache_dir, proxy, |_, _| {})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_version_from_official_url() {
        let u = "https://downloads.claude.ai/releases/win32/x64/2.7032.0.0/Claude-abc123.msix";
        assert_eq!(extract_version_from_url(u).as_deref(), Some("2.7032.0.0"));

        let u2 = "https://downloads.claude.ai/releases/win32/x64/18.35363.2/Claude-46c892d3651cef29a7cebafbbdd8b13e91f4be30.msix";
        assert_eq!(extract_version_from_url(u2).as_deref(), Some("18.35363.2"));
    }

    #[test]
    fn compares_semver_descending() {
        let mut versions = vec![
            "1.49585.0",
            "6.28899.6",
            "18.35363.2",
            "4.16336.0",
            "18.44023.0",
            "18.19841.1",
        ];
        versions.sort_by(|a, b| compare_semver_desc(a, b));
        assert_eq!(
            versions,
            vec![
                "18.44023.0",
                "18.35363.2",
                "18.19841.1",
                "6.28899.6",
                "4.16336.0",
                "1.49585.0",
            ]
        );
    }

    #[test]
    fn parses_winget_installer_yaml_for_arch() {
        let sample = "\
PackageIdentifier: Anthropic.Claude\n\
PackageVersion: 6.28899.6\n\
ReleaseDate: 2026-11-20\n\
Installers:\n\
- Platform:\n\
  - Windows.Desktop\n\
  Architecture: x64\n\
  InstallerType: msix\n\
  InstallerUrl: https://downloads.claude.ai/releases/win32/x64/6.28899.6/Claude-x64.msix\n\
  InstallerSha256: D95045A5354F2058FC380B5F1400AD3B66C841692644CB4C0C70CA3D4B6CCD5A\n\
- Platform:\n\
  - Windows.Desktop\n\
  Architecture: arm64\n\
  InstallerType: msix\n\
  InstallerUrl: https://downloads.claude.ai/releases/win32/arm64/6.28899.6/Claude-arm64.msix\n\
  InstallerSha256: DA56CBEF97FD93AEB1DA338F7820FCD281380F696FA020B86D9489232EA9D3CC\n";

        let x64 = parse_winget_installer_yaml(sample, "x86_64", "6.28899.6", "winget").unwrap();
        assert_eq!(x64.filename, "Claude-x64.msix");
        assert_eq!(
            x64.sha256.as_deref(),
            Some("d95045a5354f2058fc380b5f1400ad3b66c841692644cb4c0c70ca3d4b6ccd5a")
        );

        let arm = parse_winget_installer_yaml(sample, "aarch64", "6.28899.6", "winget").unwrap();
        assert_eq!(arm.filename, "Claude-arm64.msix");
    }
}
