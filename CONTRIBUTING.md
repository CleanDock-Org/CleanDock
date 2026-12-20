# Contributing to CleanDock v2

CleanDock v2 is a **closed beta**. It is not open source, and it is **not accepting outside code contributions**.

The open-source version of CleanDock lives on the `main` branch. If you want to contribute to that, read the
`CONTRIBUTING.md` on `main`.

## Who can contribute to v2

Only people the maintainer has invited. If you were not invited, please do not open pull requests against v2;
they will be closed.

If you were invited:

- Work from the access the maintainer gave you, and open a pull request for every change.
- Do not share, copy, mirror or publish any part of v2 (code, designs, images or builds) with anyone else.
- Run the same checks CI runs:
  `cargo fmt --all`, `cargo check --locked --all-targets --target x86_64-pc-windows-msvc`,
  `cargo test --locked --target x86_64-pc-windows-msvc`.
- Say in your pull request if any code, text or asset was made with AI tools, and where assets came from.
- Do not merge v2 into `main`. `main` is merged into v2 automatically after checks pass, and never the other way around.

## Feedback without access

Bug reports and feedback about released versions are welcome through GitHub issues, as described on `main`.
Please do not include v2 code or screenshots of unreleased designs in public issues.

## Security

Report security problems privately to the maintainer, not in public issues.
