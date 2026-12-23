# Release readiness validation
This is a source update, not a signed or tested release. It builds on the previous complete update. No new network destinations, dependencies or legal document changes are included.

## Build
On Windows 11 with Rust and the Windows SDK:
```powershell
cargo fmt --all
cargo check --locked --all-targets --target x86_64-pc-windows-msvc
cargo test --locked --target x86_64-pc-windows-msvc
cargo run --release
```
From a second PowerShell window in the project (Floating mode, one DesktopUI process):
```powershell
.\scripts\benchmark-release.ps1 -Seconds 120 -Output baseline.json
# Repeat the same workload with the updated build:
.\scripts\benchmark-release.ps1 -Seconds 120 -Output updated.json -Baseline baseline.json
```

## Scope and limitations
- Settings history is bounded to this session and undoes eligible preference keys, not Windows permission grants, startup actions, or changes made in external apps. Safety revocation is not silently undone.
- The timed preview covers selected Settings layout/integration edits, not every dock drag or independent Windows action. A crash relies on the existing taskbar journal/watchdog and saved committed profile.
- Deadlines are cooperative between native calls. An OS/COM call blocked in a driver or shell extension cannot safely be forcibly interrupted from this worker. The UI deadline leaves the worker alone rather than accumulating unbounded replacement threads.
- Incremental file indexing is memory-only, bounded and may be incomplete. It does not index file contents. Clear activity does not remove Windows history, pinned applications, backups or user files.
- Handle and GDI trends are clues, not proof of leaks; counters can be unavailable. The benchmark script measures real release process counters and does not assert performance targets.
- Remote session detection uses the Windows remote-session metric and may not identify every virtual/remote environment. Reduced motion uses the Windows client-area animation preference.
- Microsoft Store packaging and certification are separate work.