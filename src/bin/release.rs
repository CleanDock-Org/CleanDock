//! `cargo run --bin release` — Rust stand-in for `npm run release`.
//! git add . ; git commit -m "release" ; git tag v<version> ; git push ; git push origin v<version>
//! GitHub Actions then builds and publishes the Release; running DesktopUIs pick it up.
use std::process::{exit, Command};

fn git(args: &[&str]) -> bool {
    println!("> git {}", args.join(" "));
    Command::new("git")
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn main() {
    let tag = format!("v{}", env!("CARGO_PKG_VERSION"));
    if !git(&["add", "."]) {
        exit(1);
    }
    let _ = git(&["commit", "-m", "release"]); // fine if there is nothing to commit
    if !git(&["tag", &tag]) {
        eprintln!("Tag {tag} already exists. Bump `version` in Cargo.toml first.");
        exit(1);
    }
    if !git(&["push"]) || !git(&["push", "origin", &tag]) {
        exit(1);
    }
    println!("Pushed {tag}. GitHub Actions will publish the release.");
}
