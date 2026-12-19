# CLAUDE.md

@AGENTS.md

## Claude-specific notes

The imported `AGENTS.md` is the single source of truth for project rules. Do not duplicate or
contradict it here; update `AGENTS.md` instead.

- **Search the web when unsure or when you keep failing.** For Windows/Win32/WinRT questions use the
  official Microsoft documentation; for Rust crates use docs.rs for the version pinned in `Cargo.lock`
  (egui/eframe 0.29, `windows` 0.58). Prefer official docs over forum answers, and say which source you used.
  Only use sources you actually opened; do not cite pages from memory.
- **Do not fabricate.** No invented APIs, settings, versions, URLs or test results. Read the file first.
- **No copyrighted assets.** Do not create or import Microsoft/Apple logos, icons, screenshots or
  third-party artwork. Use only the project's own files in `installer/` and `docs/`.
- **License:** the project uses a custom "CleanDock Open Source Code License" (code reusable, UI/assets excluded, redistribution restricted). It is not MIT/Apache. Re-read `LICENSE` and see `AGENTS.md` section 2; never add other license headers or reuse assets.
- **Environment:** CleanDock builds and runs only on Windows 11. In a Linux/cloud sandbox you can read,
  edit and review, but you cannot compile or run it. Say so instead of implying it was tested.
- **Large files:** `src/controls.rs` and `src/app.rs` are thousands of lines. Use Grep, then Read a
  narrow range, then a targeted Edit. Never rewrite them wholesale.
- **Git:** work on the branch you were given, make focused commits, and do not create tags, releases
  or pull requests unless asked. Never run `release.ps1`.
- Subdirectory rules: `src/platform/CLAUDE.md` imports `src/platform/AGENTS.md`.
