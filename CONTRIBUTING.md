# Contributing to DesktopUI

Thanks for wanting to help! DesktopUI welcomes bug reports, ideas, documentation fixes, design feedback and code.
We try to be friendly to first-time contributors. A few simple rules make reviews faster for everyone.

Everyone works from their own fork, and maintainers review and merge. The text and the rules
below are written for DesktopUI.

**Notice: please fill in the template pull request given to you, failure to do follow these steps/rules (mentioned in this file) can be corrected or the pull request may be declined.**

## Contents

- [Ways to contribute](#ways-to-contribute)
- [Start with an issue](#start-with-an-issue)
- [How contributions work: fork and pull request](#how-contributions-work-fork-and-pull-request)
- [Use a personal fork, not an organization](#use-a-personal-fork-not-an-organization)
- [Set up your machine](#set-up-your-machine)
- [Make your change](#make-your-change)
- [Checks before you open a pull request](#checks-before-you-open-a-pull-request)
- [Code guidelines](#code-guidelines)
- [Pull request policy](#pull-request-policy)
- [AI assistance and contribution ownership](#ai-assistance-and-contribution-ownership)
- [Images, icons and other assets](#images-icons-and-other-assets)
- [Keeping your pull request up to date](#keeping-your-pull-request-up-to-date)
- [Review and merging](#review-and-merging)
- [Security problems](#security-problems)
- [Be kind](#be-kind)

## Ways to contribute

- Report a bug or a compatibility problem.
- Suggest a feature or a design improvement.
- Improve the README, comments or other documentation.
- Fix a bug or build a feature.
- Test release candidates and changes on real hardware (see [WINDOWS-TEST-CHECKLIST.md](WINDOWS-TEST-CHECKLIST.md)).

## Start with an issue

[Search the existing issues](https://github.com/DesktopUI-Team/DesktopUI/issues) first. If nothing matches, open a new one and pick
the form that fits (bug, crash, taskbar or startup problem, performance, compatibility, installer or update, feature request,
design feedback, documentation). The forms ask for the details we need, such as your DesktopUI version and Windows build.

For anything bigger than a small fix, please open an issue **before** you start coding. It lets maintainers agree on scope with
you and saves you from building something we cannot accept.

## How contributions work: fork and pull request

You do **not** need write access to this repository, and we do not create branches for contributors. DesktopUI uses the
fork-and-pull model:

1. **Fork** the DesktopUI repository to your own GitHub account.
2. **Clone** your fork and create a focused branch for your change (for example `fix-launcher-unc-path`).
3. **Make and test** your change, then commit and push the branch to your fork.
4. **Open a pull request** from your fork's branch into the project's default branch (`main`). Fill in the pull request template.
5. A maintainer reviews it. They may ask for changes before deciding whether to merge.

Opening a pull request does not give you permission to merge it, and please do not ask for direct write access just to contribute.

## Use a personal fork, not an organization

Maintainers often fix small things for you, such as a quick rebase or a typo, instead of sending you back and forth. GitHub only lets
maintainers push to a pull request branch when it comes from a **personal fork**, not from a fork owned by an organization.

So please:

- Open pull requests from a fork in your personal account.
- Leave the **Allow edits by maintainers** checkbox turned on when you open the pull request.

## Set up your machine

DesktopUI targets **Windows 11** (build 22000 or later, 64-bit) and is written in Rust.

- A stable Rust toolchain for MSVC, and the `x86_64-pc-windows-msvc` target.
- Visual Studio Build Tools with **Desktop development with C++** and the Windows SDK.
- Git.
- Inno Setup 6, only if you build the installers.

The [Developer guide in the README](README.md#developer-guide) has the exact commands. The app and its tests only build on Windows. If you
do not have Windows 11, you can still help with issues, documentation and design, or say clearly in your pull request that you could not
test your change on Windows.

## Make your change

- Keep each pull request **focused on one thing**. Unrelated fixes belong in separate pull requests.
- Use short, clear commit messages that say what changed and why.
- Keep the diff small. Do not reformat or rename code you are not changing.
- Do not change release versions, publish releases, or edit release assets. Maintainers do that.
- Do not commit credentials, personal data, build output (`target/`, `dist/`) or machine-specific paths.
- Add or update tests and documentation when it makes sense.

## Checks before you open a pull request

From the project root, on Windows:

```powershell
cargo fmt --all
cargo check --locked --all-targets --target x86_64-pc-windows-msvc
cargo test --locked --target x86_64-pc-windows-msvc
```

These are the same checks our automatic "Windows checks" workflow runs on pull requests. A passing build does not prove a feature works on real
machines, so please also test Windows-specific behavior by hand when you can. This matters most for the taskbar and Explorer replacement,
startup, keyboard handling, display scaling, media, previews and installation. [WINDOWS-TEST-CHECKLIST.md](WINDOWS-TEST-CHECKLIST.md) lists
what to try. Only report what you actually ran.

## Code guidelines

- **Follow the surrounding style.** Format with `rustfmt` (the checks fail otherwise).
- **Windows-specific code lives in `src/platform/`.** Keep `unsafe` small, explain why it is sound in a comment, and release every handle you open.
- **Never block the UI thread.** Slow work (files, Wi-Fi and Bluetooth scans, icons, update checks) runs on a worker.
- **Do not hide failures that matter.** Log with `tracing` or show the user a notice, as the existing code does.
- **Settings stay compatible.** New settings need a default and a valid range. If a change needs a migration, bump the settings version and add a test.
- **Add a test next to your fix** when it is practical, especially for pure logic.
- **Use documented Windows APIs.** Look functions up in the official Microsoft documentation instead of guessing, and avoid undocumented behavior.

DesktopUI makes a few promises to its users. Changes must not break them:

- The Windows taskbar must always come back. Restore-on-quit, crash recovery, the watchdog and `--restore-taskbar` must keep working.
- DesktopUI does not replace the Windows shell, restart Explorer as a feature, or need administrator rights.
- It does not record typed text, and it does not store passwords. Wi-Fi passwords go to Windows and are not saved.
- It does not include telemetry or analytics, and it only connects to GitHub for updates and downloads, and to supported streaming sites to get their own icon for the media player. See [Privacy Policy](Privacy%20Policy.md).
- Updates are verified before they run. Do not loosen those checks.

If your change touches one of these, say so in your pull request.

AI coding agents should also read [AGENTS.md](AGENTS.md) (and [CLAUDE.md](CLAUDE.md) for Claude Code), which contain the same rules in a form
tools can follow.

## Pull request policy

We accept changes that make sense for DesktopUI. Be ready to explain why the change is needed and what it costs to maintain, because it
affects everyone who runs DesktopUI, not only you.

- Describe what changed, why, and how you tested it. Link the related issue.
- Preserve existing behavior unless changing it is the point of the pull request.
- Small, clear, well-tested changes get reviewed fastest.
- If you are unsure whether something is in scope, ask in an issue first.

All contributions are subject to the repository's license and any contribution terms documented by the project.

## AI assistance and contribution ownership

Tools that generate code, text or images can be useful, but they do not replace the contributor. **You are responsible for everything you submit.**

- Only submit changes you understand, have read yourself, and have checked as well as you can. You should be able to explain why the change is
  needed, how it works and what trade-offs it makes.
- Write your issues, pull request descriptions, comments and review replies **in your own words**. Do not use an AI tool to speak for you.
  Check any tool output you rely on, then explain the conclusions yourself.
- **Say when AI helped.** The pull request template has a section for code, text and assets. Fill it in honestly. Using AI is fine; hiding it
  or misrepresenting it is not.
- Do not paste in code you do not have the right to use. Tools can repeat code from other projects, so check where code came from and what its
  license says.
- Review is a conversation. Stay involved until the change is finished and be ready to answer questions.
- We may close a contribution when the author cannot explain it or take responsibility for it, or when generated work was submitted without being
  checked.

## Images, icons and other assets

DesktopUI's [LICENSE](LICENSE) covers the source code. It treats UI designs, images, graphics, branding and other assets separately and does not
grant rights to reuse them. Because of that:

- Only submit assets you made yourself, or that you clearly have the right to contribute. Say where each one came from and what license it has.
- Do not add logos, icons, screenshots, wallpapers, fonts or artwork that belong to someone else, including Microsoft, Apple or other products.
  "Inspired by" means general ideas, not copied designs.
- Say if an asset was generated or edited by AI, and which tool you used.
- Please do not replace or restyle the project's existing icons and artwork unless a maintainer has agreed in an issue.

## Keeping your pull request up to date

If the default branch moves ahead while your pull request is open, you may need to update it. Assuming `origin` is your fork and `upstream` is the
official repository:

1. Fetch the latest changes: `git fetch upstream`
2. Switch to your branch and rebase it: `git switch your-branch` then `git rebase upstream/main`
3. Fix any conflicts, then run the [checks](#checks-before-you-open-a-pull-request) again.
4. Push to your fork: `git push --force-with-lease` (this is only for your own pull request branch).

If you are not comfortable with rebasing, say so in the pull request and a maintainer can help, as long as edits from maintainers are allowed.

## Review and merging

- Maintainers review and merge pull requests. Reviews are done by volunteers, so please be patient and do not ping repeatedly.
- We may ask for changes, make small edits ourselves (formatting, wording, a rebase), or decline a change that does not fit the project.
- Keep an eye on the checks. A pull request with failing checks will not be merged.

## Security problems

Do not report security problems in a public issue or pull request. Use the security page linked from the issue chooser so the problem can be
handled before it is disclosed.

## Be kind

Be respectful and constructive. Assume good intent, give clear feedback, and respond to feedback in the same way. Everyone here is helping for free.
