# Security Policy

Because **Klip** monitors the Windows clipboard, privacy and security are first-class priorities.

## Built-in Privacy Protections
- Respects Windows clipboard privacy formats (`ExcludeClipboardContentFromMonitorProcessing` and `CanIncludeInClipboardHistory`).
- Excludes major password managers by default (`1Password.exe`, `Bitwarden.exe`, `KeePass.exe`, `KeePassXC.exe`, `Dashlane.exe`, `LastPass.exe`), with user-configurable exclusions.
- Stores all clipboard history locally in `%LOCALAPPDATA%\Klip` — zero telemetry, zero cloud sync, zero network requests.

## Supported Versions

| Version | Supported |
| :--- | :---: |
| 2.1.x | Yes |
| < 2.0 | No |

## Reporting a Vulnerability
Please **do not** open a public issue for security vulnerabilities.
Instead, use GitHub's private **Security Advisories** tab (`Security → Advisories → Report a vulnerability`) to report the issue confidentially. You can expect an initial response within 72 hours.
