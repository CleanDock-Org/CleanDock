//! GitHub Releases updater: semver compare, SHA-256 verification, rename-swap of the running exe.
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Write},
    time::Duration,
};

const REPO: &str = match option_env!("CLEANDOCK_UPDATE_REPO") {
    Some(repo) => repo,
    None => "",
};
const TARGET_SUFFIX: &str = "x86_64-pc-windows-msvc.zip";

#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    pub zip_url: String,
    pub zip_name: String,
    pub sums_url: String,
}

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent("cleandock-updater")
        .timeout(Duration::from_secs(30))
        .build()?)
}

pub fn check() -> Result<Option<Update>> {
    if REPO.is_empty() {
        return Ok(None);
    }
    let rel: serde_json::Value = client()?
        .get(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .send()?
        .error_for_status()?
        .json()?;
    let tag = rel["tag_name"]
        .as_str()
        .context("no tag_name")?
        .trim_start_matches('v')
        .to_string();
    if semver::Version::parse(&tag)? <= semver::Version::parse(env!("CARGO_PKG_VERSION"))? {
        return Ok(None);
    }
    let assets = rel["assets"].as_array().context("no assets")?;
    let find = |pred: &dyn Fn(&str) -> bool| {
        assets
            .iter()
            .find(|a| a["name"].as_str().map_or(false, |n| pred(n)))
    };
    let zip = find(&|n| n.ends_with(TARGET_SUFFIX)).context("no windows zip in release")?;
    let sums = find(&|n| n == "SHA256SUMS.txt").context("no SHA256SUMS.txt in release")?;
    Ok(Some(Update {
        version: tag,
        zip_name: zip["name"].as_str().unwrap().into(),
        zip_url: zip["browser_download_url"].as_str().unwrap().into(),
        sums_url: sums["browser_download_url"].as_str().unwrap().into(),
    }))
}

/// Downloads, verifies, swaps the exe and relaunches. On success the caller should exit the process.
pub fn apply(u: &Update) -> Result<()> {
    let c = client()?;
    let zip_bytes = c.get(&u.zip_url).send()?.error_for_status()?.bytes()?;
    let sums = c.get(&u.sums_url).send()?.error_for_status()?.text()?;
    let expected = sums
        .lines()
        .find(|l| l.contains(&u.zip_name))
        .and_then(|l| l.split_whitespace().next())
        .context("hash for asset not listed")?;
    let actual: String = Sha256::digest(&zip_bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !actual.eq_ignore_ascii_case(expected) {
        bail!("checksum mismatch: refusing to install");
    }

    let exe = std::env::current_exe()?;
    let new = exe.with_file_name("cleandock.new.exe");
    let old = exe.with_file_name("cleandock.old.exe");
    let mut zip = zip::ZipArchive::new(Cursor::new(zip_bytes))?;
    let mut entry = zip
        .by_name("cleandock.exe")
        .context("cleandock.exe missing in zip")?;
    let mut out = std::fs::File::create(&new)?;
    std::io::copy(&mut entry, &mut out)?;
    out.flush()?;
    drop(out);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old)?; // Windows allows renaming a running exe
    if let Err(e) = std::fs::rename(&new, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(e.into());
    }
    std::process::Command::new(&exe)
        .arg("--wait-for-instance")
        .spawn()?;
    Ok(())
}

pub fn cleanup_old() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_file_name("cleandock.old.exe"));
    }
}
