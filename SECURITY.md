# Security Policy

Because **Klip** monitors the Windows clipboard, privacy and security are first-class priorities.

## Built-in Privacy Protections
- Respects Windows clipboard privacy formats (`ExcludeClipboardContentFromMonitorProcessing` and `CanIncludeInClipboardHistory`).
- Excludes major password managers by default (`1Password.exe`, `Bitwarden.exe`, `KeePass.exe`, `KeePassXC.exe`, `Dashlane.exe`, `LastPass.exe`), with user-configurable exclusions.
- Pure **Native Rust** binary (`iced 0.13`, `windows 0.58`, **Zero WebView2**) for **Windows 10/11**.
- Stores all clipboard history locally in `%LOCALAPPDATA%\Klip` — zero telemetry, zero cloud sync. Network access is used exclusively by the optional GitHub Releases update check (`Chanakun22/klip`) via WinHTTP with `SHA256SUMS.txt` verification using Windows CNG.

## Supported Versions

| Version | Supported |
| :--- | :---: |
| 2.3.x | Yes |
| < 2.3 | No |

## Reporting a Vulnerability
Please **do not** open a public issue for security vulnerabilities.
Instead, use GitHub's private **Security Advisories** tab (`Security → Advisories → Report a vulnerability`) to report the issue confidentially. You can expect an initial response within 72 hours.
