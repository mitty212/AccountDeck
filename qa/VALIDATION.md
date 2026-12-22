# Validation record for 0.5.2

Validated on 22 December 2026 on Windows x64 with Microsoft Edge WebView2.

The executable is 2,589,184 bytes. Its SHA-256 is `aa92a4d9952988a29cadf9b58ec4f766f45ef3e15a2b3e8e168fad88c7748061`. The PE manifest declares version `0.5.2.0` and execution level `asInvoker`.

- `cargo test --locked` passed all 23 tests, including report storage scoping, download routing, profile and session persistence, and sync input validation.
- `cargo build --release --locked` built the Windows x64 executable.
- `node qa/check_app.mjs` passed all 8 native interface checks against the release executable, covering account management, profile isolation, sleep and resume, workspace locking, and saved settings.
- `node qa/check_mass_download.mjs` passed all 8 checks against a local OMS fixture. It verified signed-in tab reuse, store selection across searches, compiling progress at 0%, 62%, and 100%, waiting for a completed report and download URL, two isolated profiles, original report filenames, download rules, scheduled runs, and pausing on an authentication failure. It also checked that saved settings contained no session tokens.
- Live verification in 0.5.1 covered authenticated Anchanto store and warehouse lookups. Report generation and downloads were exercised with the local fixture.

See [known issues](KNOWN_ISSUES.md) for the repeated PDF download failure documented in earlier versions.
