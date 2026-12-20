# Contributing to CleanDock

Thanks for your interest in contributing! CleanDock welcomes bug reports, ideas, documentation improvements, and code contributions.

## Start with an issue

For bugs, feature ideas, or substantial changes, please [search existing issues](https://github.com/CleanDock-Team/CleanDock/issues) first. If there is no relevant issue, open one to discuss the problem or proposal before investing in a large change. This helps the maintainers agree on scope and avoids duplicated work.

## Submit changes using a pull request

CleanDock uses the **fork-and-pull** model. Contributors do not need write access to the project repository:

1. Fork `CleanDock-Team/CleanDock` on GitHub.
2. Clone your fork and create a focused branch for your change.
3. Make and test your changes, then commit and push the branch to your fork.
4. Open a pull request from your fork's branch into the repository's default branch.
5. Describe what changed, why it is needed, how you tested it, and link any related issue. A maintainer will review it and may request changes before deciding whether to merge.

Opening a pull request does not grant permission to merge it. Maintainers are responsible for review and merging. Please do not ask for direct write access just to contribute.

## Development setup

See the [Developer guide in the README](README.md#developer-guide) for prerequisites and setup. The project targets Windows 11 and uses Rust with the MSVC toolchain.

Before opening a pull request, run the checks relevant to your change. For Rust changes, from the project root:

```powershell
cargo fmt --all
cargo check --locked --all-targets --target x86_64-pc-windows-msvc
cargo test --locked --target x86_64-pc-windows-msvc
```

Please also test Windows-specific behavior when possible, especially changes involving Explorer/taskbar replacement, startup, keyboard handling, display scaling, media, or installation. See [WINDOWS-TEST-CHECKLIST.md](WINDOWS-TEST-CHECKLIST.md).

## Pull request expectations

- Keep each pull request focused and explain the user-visible impact.
- Preserve existing behavior unless the change intentionally updates it.
- Add or update tests and documentation when appropriate.
- Do not include credentials, personal data, build artifacts, or unrelated changes.
- Be respectful and constructive in discussions, and respond to review feedback.
- Do not change release versions, publish releases, or modify release assets unless a maintainer asks you to.

All contributions are subject to the repository's license and any contribution terms documented by the project. If you are unsure whether a change is in scope, ask in an issue before submitting it.
