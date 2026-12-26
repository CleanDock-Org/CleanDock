# Security Policy

We take the security of CleanDock and of the people who run it seriously. This policy explains
which versions get fixes, how to report a vulnerability privately, what we consider in scope,
and what you can expect from us.

## Supported versions

Only the **latest stable release** and the current `main` branch receive security fixes.
Older versions are not patched; please update first and check whether the problem still exists.
CleanDock can update itself from public GitHub releases (Settings, Updates).

## How to report a vulnerability

**Do not open a public issue, pull request or discussion for a security problem, and do not post
details in a public chat.** Public reports let attackers see the problem before it is fixed.

Use GitHub's private vulnerability reporting:

1. Open this repository's **Security** tab.
2. Choose **Report a vulnerability**.
3. Fill in the form and submit it. Only the maintainers can see it.

(Maintainers: enable this under Settings, Code security, Private vulnerability reporting.)

Not a security problem, such as a normal bug or a feature idea?
[Create an issue](../../issues/new/choose) instead.

### What to include

- A clear description of the problem and why you think it is a security issue.
- The CleanDock version (Settings, About) and your Windows 11 version and build.
- Step-by-step instructions to reproduce it, or a proof of concept.
- The impact: what an attacker could do, and what they would need first (local access,
  administrator rights, a network position, a crafted file, and so on).
- Whether you have shared the details with anyone else.

Please do not include real passwords, Wi-Fi keys, tokens or personal files in a report.

## What is in scope

Examples of issues we want to hear about:

- **Update and installer integrity:** anything that lets an unverified or tampered installer be
  downloaded or run. The updater is meant to check the exact installer filename, declared size,
  SHA-256 and GitHub asset digest, use only restricted GitHub HTTPS endpoints, and accept only
  stable, non-draft, non-prerelease releases. Bypassing any of that is a vulnerability.
- **Privilege problems:** CleanDock is not meant to need administrator rights, install drivers or
  services, or replace the Windows shell. Any way to use CleanDock to gain higher privileges is in
  scope.
- **Unsafe handling of files and paths:** path traversal, unsafe writes outside the app's own
  folders, or tampering with the settings or taskbar recovery files in `%APPDATA%\CleanDock`.
- **Credential or data exposure:** CleanDock should not store Wi-Fi passwords or other credentials,
  record typed text, or send data to destinations other than the documented GitHub release feed and
  downloads. Anything that does so is a vulnerability.
- **Input handling:** the Windows-key hook and registered shortcuts should handle only their
  intended keys. Any behavior that captures or leaks other keystrokes is in scope.
- **Memory safety bugs** in unsafe code under `src/platform/`.
- **Taskbar safety:** CleanDock must never leave a user's Windows taskbar permanently hidden.
  A reliable way to cause that is a security and safety problem.

## What is out of scope

- Problems that need an already-compromised machine, or administrator rights the attacker
  already has, with no extra gain from CleanDock.
- Bugs without a security impact (crashes, visual glitches, compatibility). Use a normal issue.
- Findings from automated scanners with no demonstrated impact.
- Social engineering, phishing, or physical attacks.
- Denial of service by overwhelming a third-party service such as GitHub.
- Vulnerabilities in third-party code or Windows itself; report those to their own maintainers.
  If CleanDock uses a vulnerable dependency in a way that is exploitable, that is in scope.
- Missing code signing: the installers are currently unsigned, and this is known.

## What you can expect from us

These are goals, not guarantees, because CleanDock is maintained by a small team:

- **Acknowledgement** of your report within about 7 days.
- **An initial assessment** (confirmed, needs more information, or not a vulnerability) within
  about 14 days.
- **Regular updates** while we work on a fix, and a fix or mitigation as soon as we reasonably can,
  prioritised by severity.
- **Coordinated disclosure:** we will agree a disclosure date with you. We ask you to keep the
  details private until a fixed release is available, and we aim to publish within about 90 days
  of your report at the latest.
- **Credit** in the release notes or advisory if you want it. Tell us how you would like to be named,
  or that you prefer to stay anonymous.

## Good-faith research

If you act in good faith, follow this policy, and avoid privacy violations, data destruction and
service disruption, we will not take action against you for your research. Test only on machines
and accounts you own. Do not access other people's data. This is not a legal waiver, and it does
not apply to third parties.

## Fixes and advisories

Confirmed vulnerabilities are fixed in a normal release, and may be published as a GitHub
security advisory. We do not announce fixes before a release is available. Release notes live in
`CHANGELOG.md`.
