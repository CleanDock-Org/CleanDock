<!--
Thanks for contributing to CleanDock! Please read CONTRIBUTING.md first.
Open this pull request from your own fork. Write this description in your own words.
Delete any comment lines (like this one) you do not need.
-->

## Summary

<!-- What does this change, and why is it needed? Keep it focused on one thing. -->

## Related issue

<!-- For example: Fixes #123. If there is no issue, explain why this change is needed. -->

## Type of change

- [ ] Bug fix
- [ ] New feature or improvement
- [ ] UI or design change
- [ ] Documentation only
- [ ] Installer, build or CI change
- [ ] Other:

## How was it tested?

<!-- Say exactly what you ran and what you saw. Do not tick a box you did not do. -->

- [ ] `cargo fmt --all`
- [ ] `cargo check --locked --all-targets --target x86_64-pc-windows-msvc`
- [ ] `cargo test --locked --target x86_64-pc-windows-msvc`
- [ ] Tested by hand on Windows 11 (version/build: ____ )
- [ ] I could not test on Windows (explain below so a maintainer can)

Manual test notes (see `WINDOWS-TEST-CHECKLIST.md` for areas such as taskbar replacement, startup, keyboard handling, display scaling, media and installation):

## Screenshots or recordings (UI changes)

<!-- Only include images of your own work or screenshots of CleanDock itself. -->

## AI assistance and asset disclosure

Tools that write code, text or images can be useful, but you stay responsible for everything you submit.
Please be honest here; using AI is allowed, hiding it is not.

**Code**

- [ ] No AI tool wrote or changed any code in this pull request
- [ ] AI helped write or change some code
- [ ] AI wrote most of the code

**Text** (this description, comments, documentation, commit messages)

- [ ] Written by me
- [ ] AI helped with some text, and I checked and rewrote it

**Images, icons, sounds and other assets**

- [ ] This pull request adds or changes no assets
- [ ] Made entirely by me
- [ ] AI generated or edited at least one asset
- [ ] Taken from another source (list below)

If you ticked anything other than "No AI" or "no assets", fill this in:

- **Tool(s) and model(s) used:**
- **What they were used for (files, functions or assets):**
- **For every new or changed asset: file, who made it, where it came from, and its license:**

**Confirmations**

- [ ] I read and understand every change, and I can explain why it is needed and how it works
- [ ] I verified AI output instead of trusting it (API names, Windows behavior and licenses were checked against real sources)
- [ ] I did not copy code from another project without a compatible license, and I named the source here if I used any
- [ ] I did not add logos, icons, screenshots, fonts or artwork that belong to someone else (for example Microsoft or Apple)
- [ ] I have the right to contribute everything in this pull request

## Safety and privacy checklist

- [ ] The Windows taskbar is still restored on quit, crash and `--restore-taskbar`
- [ ] No keystrokes, passwords, Wi-Fi keys or other personal data are recorded or stored
- [ ] No new network connections, telemetry or analytics are added
- [ ] No secrets, build output, release versions or unrelated changes are included

## Anything reviewers should know?

<!-- Risks, trade-offs, follow-up work, or things you were unsure about. -->
