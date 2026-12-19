//! Shared GitHub Releases downloader. Never executes an unverified package.
use crate::update_state::{Release, Status, REPO};
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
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

fn valid_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    [owner, name].iter().all(|p| {
        !p.is_empty()
            && *p != "."
            && *p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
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
        .user_agent(concat!("CleanDock/", env!("CARGO_PKG_VERSION")))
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
fn release_version(rel: &serde_json::Value) -> Result<(&str, &str, semver::Version)> {
    release_version_for_channel(rel, false)
}
fn parse_release(rel: &serde_json::Value) -> Result<Release> {
    parse_release_for_channel(rel, false)
}
fn parse_release_for_channel(rel: &serde_json::Value, beta: bool) -> Result<Release> {
    let (tag, version, _) = release_version_for_channel(rel, beta)?;
    let setup_name = format!("CleanDock-Setup-{version}.exe");
    let assets = rel["assets"].as_array().context("Release missing assets")?;
    let asset = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(&setup_name))
        .context("Release has no matching Windows installer")?;
    ensure!(
        assets
            .iter()
            .any(|a| a["name"].as_str() == Some("SHA256SUMS.txt")),
        "Release has no SHA256SUMS.txt"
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

/// Last `releases/latest` response and its ETag. A `304 Not Modified` reply to
/// a conditional request does not count against GitHub's unauthenticated rate
/// limit, which the two-minute update timer would otherwise exhaust.
static LATEST_CACHE: Mutex<Option<(String, serde_json::Value)>> = Mutex::new(None);

fn latest_metadata() -> Result<serde_json::Value> {
    ensure!(valid_repo(REPO), "GitHub repository not configured");
    let cached = LATEST_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut request = client()?.get(format!(
        "https://api.github.com/repos/{REPO}/releases/latest"
    ));
    if let Some((etag, _)) = &cached {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    let response = request.send()?;
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        if let Some((_, value)) = cached {
            return Ok(value);
        }
    }
    let response = response.error_for_status()?;
    let etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let value: serde_json::Value = serde_json::from_slice(&read_limited(response)?)?;
    *LATEST_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = etag.map(|e| (e, value.clone()));
    Ok(value)
}

/// The compiled repository is supplied by release CI or the local build script.
// Used by the separately compiled downloader binary; the dock uses check().
#[allow(dead_code)]
pub fn latest() -> Result<Release> {
    parse_release(&latest_metadata()?)
}

fn status_for_release(rel: &serde_json::Value, installed: &semver::Version) -> Result<Status> {
    let (_, _, version) = release_version(rel)?;
    if &version > installed {
        // Only a newer release needs a downloadable, verifiable installer.
        Ok(Status::Available(parse_release(rel)?))
    } else {
        Ok(Status::Current)
    }
}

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
        let json: serde_json::Value = serde_json::from_slice(&get_small(
            &client()?,
            &format!("https://api.github.com/repos/{REPO}/releases?per_page=20"),
        )?)?;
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
    let path = std::env::temp_dir().join(format!("CleanDock-Setup-{}-{nonce}", std::process::id()));
    fs::create_dir(&path)?;
    Ok(path)
}

/// Remove installer folders left behind when setup shut the dock down before
/// `install` could clean up. Recent folders are kept: setup may still be running.
#[allow(dead_code)] // called by the dock, not by the downloader binary
pub fn sweep_stale_installers() {
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let is_installer_dir = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with("CleanDock-Setup-"));
        let stale = entry
            .metadata()
            .ok()
            .filter(|m| m.is_dir())
            .and_then(|m| m.modified().ok())
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > Duration::from_secs(3600));
        if is_installer_dir && stale {
            let _ = fs::remove_dir_all(entry.path());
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
) -> Result<PathBuf> {
    // Exact tag/name originate from validated semver and fixed asset names.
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
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)?;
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
    fs::rename(part, &path)?;
    progress(release.setup_size, release.setup_size);
    Ok(path)
}

/// Installer owns file replacement, taskbar recovery and relaunch. The user
/// confirms installation in its wizard; no silent updates or admin escalation.
pub fn install(release: Release, cancelled: &AtomicBool, mut publish: impl FnMut(Status)) {
    let result = (|| -> Result<()> {
        let dir = temp_dir()?;
        let result = (|| -> Result<()> {
            let path = download_to(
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
            let mut child = std::process::Command::new(&path)
                .arg("/NORESTART")
                .spawn()
                .context("Unable to start verified installer")?;
            publish(Status::InstallerOpen);
            let status = child.wait()?;
            if !status.success() {
                bail!(
                    "Setup cancelled or did not finish (exit code {:?})",
                    status.code()
                );
            }
            Ok(())
        })();
        let _ = fs::remove_dir_all(dir);
        result
    })();
    publish(match result {
        Ok(()) => Status::Finished(
            "Setup completed. Launch CleanDock from Start if it did not restart.".into(),
        ),
        Err(e) => Status::Failed(format!("{e:#}")),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repo_validation() {
        assert!(valid_repo("owner/CleanDock"));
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
            "assets":[{"name":"CleanDock-Setup-1.2.4-beta.1.exe","size":100},{"name":"SHA256SUMS.txt"}]});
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
            {"name":"CleanDock-Setup-1.2.3.exe","size":100}, {"name":"SHA256SUMS.txt"}
        ]});
        assert_eq!(parse_release(&r).unwrap().version, "1.2.3");
        r["tag_name"] = "v1.2.4".into();
        assert!(parse_release(&r).is_err());
        r["tag_name"] = "v1.2.3".into();
        r["prerelease"] = true.into();
        assert!(parse_release(&r).is_err());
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
