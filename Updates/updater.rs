//! Shared GitHub Releases downloader. Never executes an unverified package.
use crate::protected_storage as storage;
use crate::update_state::{is_valid_repo as valid_repo, Release, Status, REPO};
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_SETUP: u64 = 150 * 1024 * 1024;
const MAX_METADATA: u64 = 1024 * 1024;
const STAGE_OWNER: &str = "DesktopUI-owner-v1.txt";

fn stage_owner_bytes(dir: &Path) -> Vec<u8> {
    format!(
        "DesktopUI installer stage v1\n{}",
        dir.file_name().unwrap_or_default().to_string_lossy()
    )
    .into_bytes()
}

fn allowed_host(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "api.github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent(concat!("DesktopUI/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(240))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if allowed_host(attempt.url()) && attempt.previous().len() < 5 {
                attempt.follow()
            } else {
                attempt.error("Unexpected GitHub download redirect")
            }
        }))
        .build()?)
}
fn read_limited(response: reqwest::blocking::Response) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    response.take(MAX_METADATA + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_METADATA,
        "Release metadata too large"
    );
    Ok(bytes)
}
fn get_small(c: &reqwest::blocking::Client, url: &str) -> Result<Vec<u8>> {
    read_limited(c.get(url).send()?.error_for_status()?)
}
fn release_version_for_channel(
    rel: &serde_json::Value,
    beta: bool,
) -> Result<(&str, &str, semver::Version)> {
    ensure!(rel["draft"].as_bool() == Some(false), "Draft release");
    let prerelease = rel["prerelease"]
        .as_bool()
        .context("Missing release type")?;
    ensure!(!prerelease || beta, "No stable release available");
    let tag = rel["tag_name"].as_str().context("Release missing tag")?;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let parsed = semver::Version::parse(version)?;
    ensure!(
        parsed.build.is_empty() && prerelease == !parsed.pre.is_empty(),
        "Invalid release version"
    );
    ensure!(tag.len() <= 100, "Version tag too long");
    Ok((tag, version, parsed))
}
#[allow(dead_code)]
fn release_version(rel: &serde_json::Value) -> Result<(&str, &str, semver::Version)> {
    release_version_for_channel(rel, false)
}
fn parse_release(rel: &serde_json::Value) -> Result<Release> {
    parse_release_for_channel(rel, false)
}
fn parse_release_for_channel(rel: &serde_json::Value, beta: bool) -> Result<Release> {
    let (tag, version, _) = release_version_for_channel(rel, beta)?;
    let setup_name = format!("DesktopUI-Setup-{version}.exe");
    let assets = rel["assets"].as_array().context("Release missing assets")?;
    let mut installers = assets
        .iter()
        .filter(|a| a["name"].as_str() == Some(&setup_name));
    let asset = installers
        .next()
        .context("Release has no matching Windows installer")?;
    ensure!(
        installers.next().is_none(),
        "Release has multiple matching installers"
    );
    ensure!(
        assets
            .iter()
            .filter(|a| a["name"].as_str() == Some("SHA256SUMS.txt"))
            .count()
            == 1,
        "Release must contain exactly one SHA256SUMS.txt"
    );
    let setup_size = asset["size"].as_u64().context("Installer size missing")?;
    ensure!(
        setup_size > 0 && setup_size <= MAX_SETUP,
        "Invalid installer size"
    );
    let digest = asset["digest"].as_str().map(str::to_owned);
    Ok(Release {
        version: version.to_owned(),
        tag: tag.to_owned(),
        setup_name,
        setup_size,
        digest,
        notes: rel["body"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(16_000)
            .collect(),
    })
}

// Serialize metadata requests across UI entry points. Public release assets
// do not consume the REST API quota. Older releases retain an API fallback.
#[derive(Default)]
struct MetadataCache {
    value: Option<serde_json::Value>,
    etag: Option<String>,
    checked: Option<Instant>,
}
static LATEST_CACHE: Mutex<MetadataCache> = Mutex::new(MetadataCache {
    value: None,
    etag: None,
    checked: None,
});
static LIST_CACHE: Mutex<MetadataCache> = Mutex::new(MetadataCache {
    value: None,
    etag: None,
    checked: None,
});
static API_GATE: Mutex<u64> = Mutex::new(0);
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn cooldown_path() -> Option<PathBuf> {
    Some(
        dirs::config_dir()?
            .join("CleanDock")
            .join("github-update-cooldown.json"),
    )
}
fn api_metadata(cache: &mut MetadataCache, endpoint: &str) -> Result<serde_json::Value> {
    let mut gate = API_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let now = unix_now();
    if let Some(path) = cooldown_path() {
        if let Ok(bytes) = storage::read(&path, 4096) {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                if value["repo"].as_str() == Some(REPO) {
                    *gate = (*gate).max(
                        value["until"]
                            .as_u64()
                            .unwrap_or(0)
                            .min(now.saturating_add(86400)),
                    );
                }
            }
        }
    }
    ensure!(
        now >= *gate,
        "GitHub update checks temporarily limited; retry in {} minutes",
        gate.saturating_sub(now).div_ceil(60)
    );
    let mut request = client()?.get(format!("https://api.github.com/repos/{REPO}/{endpoint}"));
    if let Some(etag) = &cache.etag {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    let response = request.send()?;
    if matches!(response.status().as_u16(), 403 | 429) {
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
        };
        let reset = header("x-ratelimit-reset").unwrap_or(now + 3600);
        let retry = header("retry-after").unwrap_or(60);
        *gate = reset
            .max(now.saturating_add(retry))
            .min(now.saturating_add(86400));
        if let Some(path) = cooldown_path() {
            if let Ok(bytes) =
                serde_json::to_vec(&serde_json::json!({"repo": REPO, "until": *gate}))
            {
                let _ = storage::write_atomic(&path, &bytes);
            }
        }
        bail!(
            "GitHub update checks temporarily limited; retry in {} minutes",
            gate.saturating_sub(now).div_ceil(60)
        );
    }
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return cache
            .value
            .clone()
            .context("Missing cached release metadata");
    }
    let response = response.error_for_status()?;
    cache.etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    Ok(serde_json::from_slice(&read_limited(response)?)?)
}
fn latest_metadata() -> Result<serde_json::Value> {
    ensure!(valid_repo(REPO), "GitHub repository not configured");
    let mut cache = LATEST_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache
        .checked
        .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
    {
        return cache
            .value
            .clone()
            .context("Update check cooling down; retry shortly");
    }
    cache.checked = Some(Instant::now());
    let manifest = (|| -> Result<serde_json::Value> {
        // Revalidate the moving latest-release URL instead of reusing a
        // cached redirect to a previous release's immutable asset.
        let url = format!(
            "https://github.com/{REPO}/releases/latest/download/updates.json?check={}",
            unix_now()
        );
        let response = client()?
            .get(url)
            .header(reqwest::header::CACHE_CONTROL, "no-cache")
            .send()?
            .error_for_status()?;
        let value = serde_json::from_slice(&read_limited(response)?)?;
        parse_release(&value)?;
        Ok(value)
    })();
    let result = match manifest {
        Ok(value) => {
            cache.etag = None;
            Ok(value)
        }
        Err(_) => api_metadata(&mut cache, "releases/latest"),
    };
    cache.value = result.as_ref().ok().cloned();
    if result.is_err() {
        cache.etag = None;
    }
    result
}
fn release_list() -> Result<serde_json::Value> {
    ensure!(valid_repo(REPO), "GitHub repository not configured");
    let mut cache = LIST_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache
        .checked
        .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
    {
        return cache
            .value
            .clone()
            .context("Update check cooling down; retry shortly");
    }
    cache.checked = Some(Instant::now());
    let result = api_metadata(&mut cache, "releases?per_page=20");
    cache.value = result.as_ref().ok().cloned();
    if result.is_err() {
        cache.etag = None;
    }
    result
}

/// The compiled repository is supplied by release CI or the local build script.
// Used by the separately compiled downloader binary; the dock uses check().
#[allow(dead_code)]
pub fn latest() -> Result<Release> {
    parse_release(&latest_metadata()?)
}
#[allow(dead_code)]
fn status_for_release(rel: &serde_json::Value, installed: &semver::Version) -> Result<Status> {
    let (_, _, version) = release_version(rel)?;
    if &version > installed {
        // Only a newer release needs a downloadable, verifiable installer.
        Ok(Status::Available(parse_release(rel)?))
    } else {
        Ok(Status::Current)
    }
}
#[allow(dead_code)]
pub fn check() -> Status {
    if REPO.is_empty() {
        return Status::Unconfigured;
    }
    match latest_metadata().and_then(|rel| {
        status_for_release(&rel, &semver::Version::parse(env!("CARGO_PKG_VERSION"))?)
    }) {
        Ok(s) => s,
        Err(e) => {
            if e.downcast_ref::<reqwest::Error>()
                .is_some_and(|e| e.status() == Some(reqwest::StatusCode::NOT_FOUND))
            {
                Status::Failed(format!("No public stable release found for {REPO}. Publish a non-draft, non-prerelease GitHub release with the installer assets, or verify repository access."))
            } else {
                Status::Failed(format!("Update check failed: {e:#}"))
            }
        }
    }
}

/// Find the closest earlier public stable release with expected assets.
#[allow(dead_code)]
pub fn previous_stable() -> Status {
    let result = (|| -> Result<Release> {
        ensure!(valid_repo(REPO), "GitHub repository not configured");
        let installed = semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
        let json = release_list()?;
        let rows = json.as_array().context("Invalid release list")?;
        let mut previous = Vec::new();
        for row in rows.iter().take(20) {
            if let Ok((_, _, version)) = release_version(row) {
                if version < installed {
                    if let Ok(release) = parse_release(row) {
                        previous.push((version, release));
                    }
                }
            }
        }
        previous.sort_by(|a, b| b.0.cmp(&a.0));
        previous
            .into_iter()
            .next()
            .map(|(_, release)| release)
            .context("No earlier stable release with matching installer assets was found")
    })();
    match result {
        Ok(release) => Status::Available(release),
        Err(error) => Status::Failed(format!("Rollback lookup failed: {error:#}")),
    }
}

/// Opt-in preview channel. Stable releases remain eligible; never downgrade
/// or execute a draft, invalid tag, or a release lacking verified assets.
#[allow(dead_code)] // shared with the stable-only downloader binary
pub fn check_beta() -> Status {
    if REPO.is_empty() {
        return Status::Unconfigured;
    }
    let result = (|| -> Result<Status> {
        ensure!(valid_repo(REPO), "GitHub repository not configured");
        let installed = semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
        let json = release_list()?;
        let rows = json.as_array().context("Invalid release list")?;
        let mut candidates = Vec::new();
        for row in rows.iter().take(20) {
            if let Ok((_, _, version)) = release_version_for_channel(row, true) {
                if version > installed {
                    candidates.push((version, row));
                }
            }
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0));
        if let Some((_, row)) = candidates.first() {
            // Fail closed if the newest candidate is incomplete rather than
            // silently offering an older installer.
            Ok(Status::Available(parse_release_for_channel(row, true)?))
        } else {
            Ok(Status::Current)
        }
    })();
    match result {
        Ok(status) => status,
        Err(e) => Status::Failed(format!("Preview update check failed: {e:#}")),
    }
}

fn expected_hash(sums: &str, name: &str) -> Result<String> {
    let mut matches = sums.lines().filter_map(|line| {
        let (hash, filename) = line.split_once(char::is_whitespace)?;
        let filename = filename
            .trim_start()
            .strip_prefix('*')
            .unwrap_or(filename.trim_start());
        (filename == name).then_some(hash)
    });
    let hash = matches.next().context("Installer checksum missing")?;
    ensure!(matches.next().is_none(), "Duplicate installer checksum");
    ensure!(
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid SHA-256"
    );
    Ok(hash.to_ascii_lowercase())
}
fn asset_url(release: &Release, name: &str) -> String {
    format!(
        "https://github.com/{REPO}/releases/download/{}/{name}",
        release.tag
    )
}
fn temp_dir() -> Result<PathBuf> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = std::env::temp_dir().join(format!("DesktopUI-Setup-{}-{nonce}", std::process::id()));
    let _parent_guard = storage::directory(&std::env::temp_dir(), false)?;
    fs::create_dir(&path)?;
    storage::write_new(&path.join(STAGE_OWNER), &stage_owner_bytes(&path))?;
    Ok(path)
}

// The updater owns only this exact private directory naming scheme. Never
// recursively remove arbitrary temp folders or follow directory junctions.
fn installer_dir_owner(name: &str) -> Option<u32> {
    let (pid, nonce) = name.strip_prefix("DesktopUI-Setup-")?.split_once('-')?;
    if pid.is_empty()
        || nonce.is_empty()
        || !pid.bytes().all(|b| b.is_ascii_digit())
        || !nonce.bytes().all(|b| b.is_ascii_digit())
        || nonce.parse::<u128>().is_err()
    {
        return None;
    }
    let pid = pid.parse::<u32>().ok()?;
    (pid != 0).then_some(pid)
}

fn installer_marker_pid(name: &str) -> Option<u32> {
    let pid = name.strip_prefix("installer-")?.strip_suffix(".pid")?;
    if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid = pid.parse::<u32>().ok()?;
    (pid != 0).then_some(pid)
}

fn verified_setup_name(name: &str) -> bool {
    name.strip_prefix("DesktopUI-Setup-")
        .and_then(|rest| rest.strip_suffix(".exe"))
        .is_some_and(|version| semver::Version::parse(version).is_ok())
}

#[cfg(windows)]
fn live_processes() -> Option<std::collections::HashSet<u32>> {
    use windows::Win32::{
        Foundation::{CloseHandle, ERROR_NO_MORE_FILES},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
    };
    // A read-only snapshot includes processes we may not have permission to
    // open. An incomplete snapshot is never treated as evidence of an exit.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let result = (|| {
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            Process32FirstW(snapshot, &mut entry).ok()?;
            let mut pids = std::collections::HashSet::new();
            loop {
                pids.insert(entry.th32ProcessID);
                match Process32NextW(snapshot, &mut entry) {
                    Ok(()) => {}
                    Err(error)
                        if error.code()
                            == windows::core::HRESULT::from_win32(ERROR_NO_MORE_FILES.0) =>
                    {
                        return Some(pids)
                    }
                    Err(_) => return None,
                }
            }
        })();
        let _ = CloseHandle(snapshot);
        result
    }
}

#[cfg(windows)]
fn stale_plain_entry(path: &Path, directory: bool, now: SystemTime) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    fs::symlink_metadata(path).ok().is_some_and(|meta| {
        meta.is_dir() == directory
            && (directory || meta.is_file())
            && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
            && meta
                .modified()
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age >= Duration::from_secs(24 * 60 * 60))
    })
}

/// Clean up abandoned downloads on startup and before a new installation.
/// Never delete a verified executable without a recorded, no-longer-running
/// installer PID. Older unmarked executables are intentionally left alone.
#[allow(dead_code)] // also included by the downloader binary
pub fn sweep_stale_installers() {
    #[cfg(windows)]
    {
        let Ok(_temp_guard) = storage::directory(&std::env::temp_dir(), false) else {
            return;
        };
        let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
            return;
        };
        let Some(live) = live_processes() else {
            return;
        };
        let now = SystemTime::now();
        for entry in entries.take(4096).flatten() {
            let name = entry.file_name();
            let Some(owner) = name.to_str().and_then(installer_dir_owner) else {
                continue;
            };
            let dir = entry.path();
            if owner == std::process::id()
                || live.contains(&owner)
                || !stale_plain_entry(&dir, true, now)
            {
                continue;
            }
            let Ok(dir_guard) = storage::directory(&dir, false) else {
                continue;
            };
            let owner_marker = dir.join(STAGE_OWNER);
            if storage::read(&owner_marker, 1024).ok().as_deref()
                != Some(stage_owner_bytes(&dir).as_slice())
            {
                // Existing or unrecognized directories are never assumed to be ours.
                continue;
            }
            let Ok(children) = fs::read_dir(&dir) else {
                continue;
            };
            let mut files = Vec::new();
            let mut marker = None;
            let mut has_exe = false;
            let mut safe = true;
            for (index, child) in children.enumerate() {
                if index >= 16 {
                    safe = false;
                    break;
                }
                let Ok(child) = child else {
                    safe = false;
                    break;
                };
                let path = child.path();
                let name = child.file_name();
                let Some(name) = name.to_str() else {
                    safe = false;
                    break;
                };
                if !stale_plain_entry(&path, false, now) {
                    safe = false;
                    break;
                }
                if name == STAGE_OWNER {
                    continue;
                }
                if name == "setup.part" {
                    files.push(path);
                } else if verified_setup_name(name) && !has_exe {
                    has_exe = true;
                    files.push(path);
                } else if let Some(pid) = installer_marker_pid(name) {
                    if marker.is_some() || live.contains(&pid) {
                        safe = false;
                        break;
                    }
                    marker = Some(path);
                } else {
                    safe = false;
                    break;
                }
            }
            if !safe || (has_exe && marker.is_none()) {
                continue;
            }
            // Only remove recognized files; keep the marker if removal fails.
            // Windows may reject deletion of an executable still being used.
            if files.iter().all(|path| {
                stale_plain_entry(path, false, now) && storage::remove_file(path).is_ok()
            }) {
                if let Some(path) = marker {
                    if stale_plain_entry(&path, false, now) {
                        let _ = storage::remove_file(&path);
                    }
                }
                let _ = storage::remove_file(&owner_marker);
                drop(dir_guard);
                let _ = fs::remove_dir(&dir);
            }
        }
    }
}

fn verify_stream(
    mut source: impl Read,
    mut out: impl Write,
    size: u64,
    expected: &str,
    progress: &mut impl FnMut(u64, u64),
    cancelled: &AtomicBool,
) -> Result<()> {
    ensure!(size > 0 && size <= MAX_SETUP, "Invalid installer size");
    let mut hash = Sha256::new();
    let mut total = 0u64;
    let mut buf = [0u8; 64 * 1024];
    let mut last = Instant::now() - Duration::from_secs(1);
    progress(0, size);
    loop {
        ensure!(!cancelled.load(Ordering::Acquire), "Download cancelled");
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure!(
            total <= size && total <= MAX_SETUP,
            "Installer larger than expected"
        );
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        if last.elapsed() >= Duration::from_millis(120) {
            progress(total, size);
            last = Instant::now();
        }
    }
    ensure!(total == size, "Incomplete installer download");
    let actual = format!("{:x}", hash.finalize());
    ensure!(
        actual == expected,
        "Checksum mismatch: installer was not started"
    );
    Ok(())
}
fn download_to(
    release: &Release,
    dir: &Path,
    progress: &mut impl FnMut(u64, u64),
    cancelled: &AtomicBool,
) -> Result<(PathBuf, String)> {
    // Exact tag/name originate from validated semver and fixed asset names.
    ensure!(
        verified_setup_name(&release.setup_name)
            && release.setup_name == format!("DesktopUI-Setup-{}.exe", release.version),
        "Invalid installer filename"
    );
    ensure!(!cancelled.load(Ordering::Acquire), "Download cancelled");
    let c = client()?;
    let sums = get_small(&c, &asset_url(release, "SHA256SUMS.txt"))?;
    let expected = expected_hash(std::str::from_utf8(&sums)?, &release.setup_name)?;
    if let Some(digest) = &release.digest {
        ensure!(
            digest.eq_ignore_ascii_case(&format!("sha256:{expected}")),
            "GitHub asset digest disagrees with release checksum"
        );
    }
    let mut source = c
        .get(asset_url(release, &release.setup_name))
        .send()?
        .error_for_status()?;
    let part = dir.join("setup.part");
    let mut out = storage::create_new(&part)?;
    verify_stream(
        &mut source,
        &mut out,
        release.setup_size,
        &expected,
        progress,
        cancelled,
    )?;
    out.sync_all()?;
    drop(out);
    let path = dir.join(&release.setup_name);
    storage::move_new(&part, &path)?;
    progress(release.setup_size, release.setup_size);
    Ok((path, expected))
}

/// Installer owns file replacement, taskbar recovery and relaunch. The user
/// confirms installation in its wizard; no silent updates or admin escalation.
pub fn install(release: Release, cancelled: &AtomicBool, mut publish: impl FnMut(Status)) {
    let result = (|| -> Result<()> {
        sweep_stale_installers();
        let dir = temp_dir()?;
        let dir_guard = storage::directory(&dir, false)?;
        let mut safe_to_clean = true;
        let mut marker_path = None;
        let result = (|| -> Result<()> {
            let (path, expected) = download_to(
                &release,
                &dir,
                &mut |received, total| {
                    publish(Status::Downloading {
                        release: release.clone(),
                        received,
                        total,
                    })
                },
                cancelled,
            )?;
            ensure!(!cancelled.load(Ordering::Acquire), "Download cancelled");
            // Reverify the final executable from an open handle. Deny write
            // and delete sharing until CreateProcess has opened the same file.
            let (_file_guard, verified) = storage::open_read(&path)?;
            verify_stream(
                &verified,
                std::io::sink(),
                release.setup_size,
                &expected,
                &mut |_, _| {},
                cancelled,
            )?;
            let mut child = std::process::Command::new(&path)
                .arg("/NORESTART")
                .spawn()
                .context("Unable to start verified installer")?;
            safe_to_clean = false;
            drop(verified);
            // If setup closes the dock, a later startup may remove the download
            // only after the installer itself is no longer present.
            let marker = dir.join(format!("installer-{}.pid", child.id()));
            if storage::write_new(&marker, b"").is_ok() {
                marker_path = Some(marker);
            }
            publish(Status::InstallerOpen);
            let status = child.wait()?;
            safe_to_clean = true;
            if !status.success() {
                bail!(
                    "Setup cancelled or did not finish (exit code {:?})",
                    status.code()
                );
            }
            Ok(())
        })();
        if safe_to_clean {
            // Only files this attempt could have created; never recurse.
            let _ = storage::remove_file(&dir.join("setup.part"));
            if verified_setup_name(&release.setup_name) {
                let _ = storage::remove_file(&dir.join(&release.setup_name));
            }
            if let Some(marker) = marker_path {
                let _ = storage::remove_file(&marker);
            }
            let _ = storage::remove_file(&dir.join(STAGE_OWNER));
        }
        drop(dir_guard);
        if safe_to_clean {
            let _ = fs::remove_dir(&dir);
        }
        result
    })();
    publish(match result {
        Ok(()) => Status::Finished(
            "Setup completed. Launch DesktopUI from Start if it did not restart.".into(),
        ),
        Err(e) => Status::Failed(format!("{e:#}")),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cleanup_matches_only_owned_names() {
        assert_eq!(installer_dir_owner("DesktopUI-Setup-123-456789"), Some(123));
        for bad in [
            "DesktopUI-Setup-0-123",
            "DesktopUI-Setup-other",
            "DesktopUI-Setup-2-3-extra",
            "DesktopUI-Setup-2-../x",
            "DesktopUI-setup-2-3",
        ] {
            assert_eq!(installer_dir_owner(bad), None);
        }
        assert_eq!(installer_marker_pid("installer-42.pid"), Some(42));
        assert_eq!(installer_marker_pid("installer-0.pid"), None);
        assert_eq!(installer_marker_pid("installer-42.exe"), None);
        assert!(verified_setup_name("DesktopUI-Setup-0.9.1-beta.2.exe"));
        assert!(!verified_setup_name("DesktopUI-Setup-unknown.exe"));
        assert!(!verified_setup_name("install-engine.exe"));
    }

    #[test]
    fn repo_validation() {
        assert!(valid_repo("owner/DesktopUI"));
        for bad in [
            "",
            "https://github.com/a/b",
            "../repo",
            "a/b/c",
            "a/b?x",
            "a/",
        ] {
            assert!(!valid_repo(bad));
        }
    }
    #[test]
    fn same_or_older_stable_release_is_current_without_installer() {
        let rel = serde_json::json!({"tag_name": "v1.2.3", "draft": false, "prerelease": false});
        assert_eq!(
            status_for_release(&rel, &semver::Version::new(1, 2, 3)).unwrap(),
            Status::Current
        );
        assert_eq!(
            status_for_release(&rel, &semver::Version::new(1, 2, 4)).unwrap(),
            Status::Current
        );
        assert!(status_for_release(&rel, &semver::Version::new(1, 2, 2)).is_err());
    }

    #[test]
    fn preview_requires_opt_in_and_matching_public_tag() {
        let beta = serde_json::json!({"tag_name":"v1.2.4-beta.1","draft":false,"prerelease":true,
            "assets":[{"name":"DesktopUI-Setup-1.2.4-beta.1.exe","size":100},{"name":"SHA256SUMS.txt"}]});
        assert!(parse_release(&beta).is_err());
        assert!(parse_release_for_channel(&beta, true).is_ok());
        let mut draft = beta.clone();
        draft["draft"] = true.into();
        assert!(parse_release_for_channel(&draft, true).is_err());
    }

    #[test]
    fn checksum_requires_exact_unique_filename() {
        let h = "a".repeat(64);
        assert_eq!(
            expected_hash(&format!("{h}  Setup.exe"), "Setup.exe").unwrap(),
            h
        );
        assert!(expected_hash(&format!("{h}  other-Setup.exe"), "Setup.exe").is_err());
        assert!(expected_hash(&format!("{h}  Setup.exe\n{h} *Setup.exe"), "Setup.exe").is_err());
        assert!(expected_hash("bad  Setup.exe", "Setup.exe").is_err());
    }
    #[test]
    fn release_requires_matching_installer_and_sums() {
        let mut r = serde_json::json!({"tag_name":"v1.2.3","draft":false,"prerelease":false,"assets":[
            {"name":"DesktopUI-Setup-1.2.3.exe","size":100}, {"name":"SHA256SUMS.txt"}
        ]});
        assert_eq!(parse_release(&r).unwrap().version, "1.2.3");
        r["tag_name"] = "v1.2.4".into();
        assert!(parse_release(&r).is_err());
        r["tag_name"] = "v1.2.3".into();
        r["prerelease"] = true.into();
        assert!(parse_release(&r).is_err());
    }
    #[test]
    fn rejects_ambiguous_release_assets() {
        let mut release = serde_json::json!({"tag_name":"v1.2.3","draft":false,"prerelease":false,"assets":[
            {"name":"DesktopUI-Setup-1.2.3.exe","size":100}, {"name":"SHA256SUMS.txt"}, {"name":"SHA256SUMS.txt"}
        ]});
        assert!(parse_release(&release).is_err());
        release["assets"][2] = serde_json::json!({"name":"DesktopUI-Setup-1.2.3.exe","size":100});
        assert!(parse_release(&release).is_err());
    }
    #[test]
    fn verifies_stream_and_rejects_corruption_or_size_mismatch() {
        let bytes = b"example installer bytes";
        let hash = format!("{:x}", Sha256::digest(bytes));
        let mut output = Vec::new();
        verify_stream(
            &bytes[..],
            &mut output,
            bytes.len() as u64,
            &hash,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(output, bytes);
        assert!(verify_stream(
            &bytes[..],
            Vec::new(),
            bytes.len() as u64,
            &"0".repeat(64),
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .is_err());
        assert!(verify_stream(
            &bytes[..],
            Vec::new(),
            bytes.len() as u64 + 1,
            &hash,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .is_err());
        assert!(verify_stream(
            &bytes[..],
            Vec::new(),
            bytes.len() as u64 - 1,
            &hash,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .is_err());
    }
    #[test]
    fn a_cancelled_download_never_verifies() {
        let bytes = b"setup";
        let hash = format!("{:x}", Sha256::digest(bytes));
        let mut output = Vec::new();
        assert!(verify_stream(
            &bytes[..],
            &mut output,
            bytes.len() as u64,
            &hash,
            &mut |_, _| {},
            &AtomicBool::new(true)
        )
        .is_err());
        assert!(output.is_empty());
    }
    #[test]
    fn rejects_untrusted_redirects() {
        for url in [
            "http://github.com/a",
            "https://github.com.evil.test",
            "https://example.test",
        ] {
            assert!(!allowed_host(&url.parse().unwrap()));
        }
        assert!(allowed_host(
            &"https://release-assets.githubusercontent.com/a"
                .parse()
                .unwrap()
        ));
    }
}
