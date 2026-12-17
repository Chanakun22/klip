use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use url::Url;

pub const REPO_OWNER: &str = "Chanakun22";
pub const REPO_NAME: &str = "klip";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const LATEST_RELEASE_API: &str = "https://api.github.com/repos/Chanakun22/klip/releases/latest";
const MAX_API_BYTES: usize = 512 * 1024; // 512 KB
const MAX_BINARY_BYTES: usize = 64 * 1024 * 1024; // 64 MB
const MAX_REDIRECTS: usize = 5;

const ALLOWED_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub exe_asset_name: String,
    pub exe_url: String,
    pub checksums_url: String,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

/// Parses a strict `major.minor.patch` SemVer string (optional leading `v`/`V`).
/// Pre-release tags (e.g. `2.2.0-beta.1`) return `None` so stable users never auto-upgrade to pre-releases.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    if stripped.contains('-') || stripped.contains('+') {
        return None;
    }
    let mut parts = stripped.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Parses a `SHA256SUMS.txt` manifest (`<64-hex>  <filename>`) and extracts the 32-byte digest for `asset_name`.
pub fn parse_sha256_for_asset(sums_text: &str, asset_name: &str) -> Option<[u8; 32]> {
    for line in sums_text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(hex_hash), Some(raw_file)) = (parts.next(), parts.next()) else {
            continue;
        };
        let file = raw_file.trim_start_matches('*');
        if file == asset_name && hex_hash.len() == 64 {
            return decode_hex_32(hex_hash);
        }
    }
    None
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Validates that a URL is HTTPS and targets an allowlisted GitHub release host.
pub fn validate_release_url(raw: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw).map_err(|e| format!("Invalid URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("Refused non-HTTPS update URL".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Missing host in update URL".to_string())?
        .to_ascii_lowercase();
    if !ALLOWED_HOSTS.iter().any(|allowed| *allowed == host) {
        return Err(format!("Blocked untrusted update host: {host}"));
    }
    Ok(parsed)
}

/// Parses GitHub's `/releases/latest` JSON payload into a verified `ReleaseInfo` if newer than `current_version`.
pub fn parse_release_response(json_bytes: &[u8], current_version: &str) -> Result<Option<ReleaseInfo>, String> {
    let rel: GhRelease =
        serde_json::from_slice(json_bytes).map_err(|e| format!("Invalid release JSON: {e}"))?;
    if rel.draft || rel.prerelease {
        return Ok(None);
    }
    if !is_newer_version(current_version, &rel.tag_name) {
        return Ok(None);
    }
    let expected_exe = format!("klip-{}-windows-x64.exe", rel.tag_name);
    let exe_asset = rel
        .assets
        .iter()
        .find(|a| a.name == expected_exe)
        .ok_or_else(|| format!("Release {} is missing asset {expected_exe}", rel.tag_name))?;
    let sums_asset = rel
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS.txt")
        .ok_or_else(|| format!("Release {} is missing SHA256SUMS.txt", rel.tag_name))?;

    validate_release_url(&exe_asset.browser_download_url)?;
    validate_release_url(&sums_asset.browser_download_url)?;

    let version = rel
        .tag_name
        .trim_start_matches(['v', 'V'])
        .to_string();

    Ok(Some(ReleaseInfo {
        version,
        tag: rel.tag_name,
        exe_asset_name: exe_asset.name.clone(),
        exe_url: exe_asset.browser_download_url.clone(),
        checksums_url: sums_asset.browser_download_url.clone(),
    }))
}

/// Checks GitHub Releases API for a newer stable version of Klip.
pub fn check_for_update() -> Result<Option<ReleaseInfo>, String> {
    let body = http_get_https(
        LATEST_RELEASE_API,
        Some("Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"),
        MAX_API_BYTES,
    )?;
    parse_release_response(&body, CURRENT_VERSION)
}

/// Downloads the release binary + `SHA256SUMS.txt`, verifies PE header and SHA-256 digest via
/// Windows CNG, stages it on the same volume as `current_exe`, and atomically swaps it in place.
/// Returns the path of the updated executable to relaunch.
pub fn download_verify_and_stage_replace(release: &ReleaseInfo) -> Result<PathBuf, String> {
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Failed to locate current exe: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Current executable has no parent directory".to_string())?;

    // 1. Download and parse SHA256SUMS.txt
    let sums_bytes = http_get_https(&release.checksums_url, None, MAX_API_BYTES)?;
    let sums_text = std::str::from_utf8(&sums_bytes)
        .map_err(|_| "SHA256SUMS.txt is not valid UTF-8".to_string())?;
    let expected_sha256 = parse_sha256_for_asset(sums_text, &release.exe_asset_name)
        .ok_or_else(|| format!("No SHA-256 entry found for {}", release.exe_asset_name))?;

    // 2. Download binary
    let exe_bytes = http_get_https(&release.exe_url, None, MAX_BINARY_BYTES)?;
    if exe_bytes.len() < 64 * 1024 || &exe_bytes[0..2] != b"MZ" {
        return Err("Downloaded artifact is not a valid Windows PE executable".to_string());
    }

    // 3. Verify SHA-256 via Windows CNG BCrypt
    let actual_sha256 = sha256_cng(&exe_bytes)?;
    if actual_sha256 != expected_sha256 {
        return Err("SHA-256 checksum verification failed; update aborted".to_string());
    }

    // 4. Write staged temp file on the SAME volume as current_exe for atomic NTFS rename
    let staged_path = exe_dir.join(format!(".klip-update-{}.tmp", release.tag));
    {
        let mut f = File::create(&staged_path)
            .map_err(|e| format!("Cannot write update in app folder (permission denied?): {e}"))?;
        f.write_all(&exe_bytes)
            .map_err(|e| format!("Failed to write staged binary: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("Failed to flush staged binary: {e}"))?;
    }

    // 5. Atomic in-place swap (Windows permits renaming a running executable on the same volume)
    if let Err(e) = atomic_swap_executable(&current_exe, &staged_path) {
        let _ = fs::remove_file(&staged_path);
        return Err(e);
    }

    Ok(current_exe)
}

/// Atomically replaces `target_exe` with `staged_file` by renaming the running `target_exe`
/// to `target_exe.old`, then renaming `staged_file` to `target_exe`, with rollback on failure.
pub fn atomic_swap_executable(target_exe: &Path, staged_file: &Path) -> Result<(), String> {
    let exe_name = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Invalid executable filename".to_string())?;
    let old_exe = target_exe.with_file_name(format!("{exe_name}.old"));

    let _ = fs::remove_file(&old_exe);
    move_file_replace(target_exe, &old_exe)
        .map_err(|e| format!("Failed to stage running executable backup: {e}"))?;

    if let Err(e) = move_file_replace(staged_file, target_exe) {
        // Best-effort rollback so the user is never left without klip.exe
        let _ = move_file_replace(&old_exe, target_exe);
        return Err(format!("Failed to install new executable: {e}"));
    }
    Ok(())
}

/// Cleans up `.old` backup and stale `.klip-update-*.tmp` files left by a previous self-update.
pub fn cleanup_previous_update() {
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    let Some(exe_dir) = current_exe.parent() else {
        return;
    };
    if let Some(exe_name) = current_exe.file_name().and_then(|n| n.to_str()) {
        let old_exe = exe_dir.join(format!("{exe_name}.old"));
        if old_exe.exists() {
            let _ = fs::remove_file(&old_exe);
        }
    }
    if let Ok(entries) = fs::read_dir(exe_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with(".klip-update-") && name.ends_with(".tmp") {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
}

#[cfg(windows)]
fn move_file_replace(src: &Path, dst: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        MoveFileExW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(|e| format!("{e}"))
    }
}

#[cfg(not(windows))]
fn move_file_replace(src: &Path, dst: &Path) -> Result<(), String> {
    fs::rename(src, dst).map_err(|e| format!("{e}"))
}

#[cfg(windows)]
pub fn sha256_cng(data: &[u8]) -> Result<[u8; 32], String> {
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

    let mut out = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    if status.is_ok() {
        Ok(out)
    } else {
        Err(format!("BCryptHash failed: 0x{:08X}", status.0 as u32))
    }
}

#[cfg(not(windows))]
pub fn sha256_cng(_data: &[u8]) -> Result<[u8; 32], String> {
    Err("Windows CNG SHA-256 is only supported on Windows".to_string())
}

#[cfg(windows)]
fn http_get_https(
    initial_url: &str,
    extra_headers: Option<&str>,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    use std::ffi::c_void;
    use windows::core::{PCWSTR, w};
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
        WINHTTP_QUERY_STATUS_CODE,
    };

    struct HandleGuard(*mut c_void);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    let agent: Vec<u16> = format!("Klip/{CURRENT_VERSION}\0").encode_utf16().collect();
    let session = unsafe {
        WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err("WinHttpOpen failed".to_string());
    }
    let _session_guard = HandleGuard(session);
    unsafe {
        let _ = WinHttpSetTimeouts(session, 10_000, 10_000, 15_000, 30_000);
    }

    let mut current_url = initial_url.to_string();
    for _hop in 0..=MAX_REDIRECTS {
        let parsed = validate_release_url(&current_url)?;
        let host = parsed.host_str().ok_or_else(|| "Missing host".to_string())?;
        let port = parsed.port_or_known_default().unwrap_or(443);
        let mut path_and_query = parsed.path().to_string();
        if let Some(q) = parsed.query() {
            path_and_query.push('?');
            path_and_query.push_str(q);
        }

        let host_w: Vec<u16> = host.encode_utf16().chain(Some(0)).collect();
        let path_w: Vec<u16> = path_and_query.encode_utf16().chain(Some(0)).collect();

        let connect = unsafe { WinHttpConnect(session, PCWSTR(host_w.as_ptr()), port, 0) };
        if connect.is_null() {
            return Err(format!("WinHttpConnect failed for {host}"));
        }
        let _connect_guard = HandleGuard(connect);

        let req = unsafe {
            WinHttpOpenRequest(
                connect,
                w!("GET"),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if req.is_null() {
            return Err("WinHttpOpenRequest failed".to_string());
        }
        let _req_guard = HandleGuard(req);

        // Disable automatic redirects so every redirect hop is checked against ALLOWED_HOSTS + HTTPS
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        unsafe {
            WinHttpSetOption(
                Some(req),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(std::slice::from_raw_parts(
                    (&policy as *const u32) as *const u8,
                    std::mem::size_of::<u32>(),
                )),
            )
            .map_err(|e| format!("Failed to disable WinHTTP redirects: {e}"))?;
        }

        let headers_w: Option<Vec<u16>> = extra_headers.map(|h| h.encode_utf16().collect());
        let send_res = unsafe {
            WinHttpSendRequest(
                req,
                headers_w.as_deref(),
                None,
                0,
                0,
                0,
            )
        };
        send_res.map_err(|e| format!("Network request failed: {e}"))?;

        unsafe { WinHttpReceiveResponse(req, std::ptr::null_mut()) }
            .map_err(|e| format!("Failed to receive HTTP response: {e}"))?;

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status_code as *mut u32) as *mut c_void),
                &mut status_len,
                std::ptr::null_mut(),
            )
        }
        .map_err(|e| format!("Failed to read HTTP status: {e}"))?;

        if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
            let mut loc_len: u32 = 0;
            let _ = unsafe {
                WinHttpQueryHeaders(
                    req,
                    WINHTTP_QUERY_LOCATION,
                    PCWSTR::null(),
                    None,
                    &mut loc_len,
                    std::ptr::null_mut(),
                )
            };
            if loc_len == 0 || loc_len > 16_384 {
                return Err("Redirect missing Location header".to_string());
            }
            let mut loc_buf = vec![0u16; (loc_len as usize) / 2 + 1];
            unsafe {
                WinHttpQueryHeaders(
                    req,
                    WINHTTP_QUERY_LOCATION,
                    PCWSTR::null(),
                    Some(loc_buf.as_mut_ptr() as *mut c_void),
                    &mut loc_len,
                    std::ptr::null_mut(),
                )
            }
            .map_err(|e| format!("Failed to read redirect Location: {e}"))?;
            let nul_pos = loc_buf.iter().position(|&c| c == 0).unwrap_or(loc_buf.len());
            current_url = String::from_utf16_lossy(&loc_buf[..nul_pos]);
            continue;
        }

        if status_code != 200 {
            return Err(format!("HTTP status {status_code}"));
        }

        let mut body = Vec::new();
        loop {
            let mut avail: u32 = 0;
            unsafe { WinHttpQueryDataAvailable(req, &mut avail) }
                .map_err(|e| format!("WinHttpQueryDataAvailable failed: {e}"))?;
            if avail == 0 {
                break;
            }
            let chunk_len = (avail as usize).min(64 * 1024);
            if body.len().saturating_add(chunk_len) > max_bytes {
                return Err("Downloaded payload exceeded size limit".to_string());
            }
            let start = body.len();
            body.resize(start + chunk_len, 0);
            let mut read_bytes: u32 = 0;
            unsafe {
                WinHttpReadData(
                    req,
                    body[start..].as_mut_ptr() as *mut c_void,
                    chunk_len as u32,
                    &mut read_bytes,
                )
            }
            .map_err(|e| format!("WinHttpReadData failed: {e}"))?;
            body.truncate(start + read_bytes as usize);
            if read_bytes == 0 {
                break;
            }
        }
        return Ok(body);
    }

    Err("Too many HTTP redirects".to_string())
}

#[cfg(not(windows))]
fn http_get_https(
    _initial_url: &str,
    _extra_headers: Option<&str>,
    _max_bytes: usize,
) -> Result<Vec<u8>, String> {
    Err("WinHTTP updater is only supported on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_handles_v_prefix_and_rejects_prerelease() {
        assert_eq!(parse_semver("2.1.3"), Some((2, 1, 3)));
        assert_eq!(parse_semver("v2.2.0"), Some((2, 2, 0)));
        assert_eq!(parse_semver("v2.2.0-rc.1"), None);
        assert!(is_newer_version("2.1.3", "v2.1.4"));
        assert!(is_newer_version("2.1.3", "v2.2.0"));
        assert!(is_newer_version("2.1.3", "v3.0.0"));
        assert!(!is_newer_version("2.1.3", "v2.1.3"));
        assert!(!is_newer_version("2.1.3", "v2.1.2"));
        assert!(!is_newer_version("2.1.3", "v2.2.0-beta.1"));
    }

    #[test]
    fn sha256_manifest_parser_and_cng_digest_verify_exact_match() {
        let digest = sha256_cng(b"klip-test-payload").expect("CNG SHA-256 should succeed");
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let sums = format!(
            "# comment header\n\
             single_token_line\n\
             0000000000000000000000000000000000000000000000000000000000000000  klip-v2.2.0-windows-x64.zip\n\
             {hex}  klip-v2.2.0-windows-x64.exe\n"
        );
        let parsed = parse_sha256_for_asset(&sums, "klip-v2.2.0-windows-x64.exe");
        assert_eq!(parsed, Some(digest));
        assert_eq!(parse_sha256_for_asset(&sums, "missing.exe"), None);
    }

    #[test]
    fn release_url_allowlist_blocks_http_and_untrusted_hosts() {
        assert!(validate_release_url("https://api.github.com/repos/Chanakun22/klip/releases/latest").is_ok());
        assert!(validate_release_url("https://objects.githubusercontent.com/some/path").is_ok());
        assert!(validate_release_url("http://github.com/Chanakun22/klip").is_err());
        assert!(validate_release_url("https://evil.example.com/klip.exe").is_err());
    }

    #[test]
    fn parse_release_response_extracts_matching_assets_only_when_newer() {
        let json = br#"{
            "tag_name": "v2.2.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "klip-v2.2.0-windows-x64.exe",
                    "browser_download_url": "https://github.com/Chanakun22/klip/releases/download/v2.2.0/klip-v2.2.0-windows-x64.exe"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/Chanakun22/klip/releases/download/v2.2.0/SHA256SUMS.txt"
                }
            ]
        }"#;
        let info = parse_release_response(json, "2.1.3")
            .expect("valid release JSON")
            .expect("should detect newer version");
        assert_eq!(info.version, "2.2.0");
        assert_eq!(info.exe_asset_name, "klip-v2.2.0-windows-x64.exe");

        // Same version returns None
        assert_eq!(parse_release_response(json, "2.2.0").unwrap(), None);
    }

    #[test]
    fn atomic_swap_replaces_target_and_keeps_old_backup() {
        let dir = std::env::temp_dir().join("klip_test_atomic_swap");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let target = dir.join("klip.exe");
        let staged = dir.join(".klip-update-v2.2.0.tmp");
        let old = dir.join("klip.exe.old");
        fs::write(&target, b"OLD_BINARY").unwrap();
        fs::write(&staged, b"NEW_BINARY").unwrap();

        atomic_swap_executable(&target, &staged).expect("atomic swap must succeed");
        assert_eq!(fs::read(&target).unwrap(), b"NEW_BINARY");
        assert_eq!(fs::read(&old).unwrap(), b"OLD_BINARY");
        assert!(!staged.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
