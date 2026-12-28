# Validation record for 0.6.2

Validated on 29 December 2026 on Windows x64 with Microsoft Edge WebView2.

The executable is 2,924,544 bytes. Its SHA-256 is `fcc49d1eda51e4837837d8f2f66b562dc2643c11ad84a1227701d5a34ec06fc9`. The PE manifest declares version `0.6.2.0` and execution level `asInvoker`.

- `cargo test --locked` passed all 27 tests.
- `cargo build --release --locked` built the Windows x64 executable.
- `node qa/check_app.mjs` passed all 9 native interface checks against the final release executable, including graceful quit after session saving.
- `node qa/check_mass_download.mjs` passed all 10 Anchanto checks. New cases used the Refresh status button to retrieve changed store and warehouse names, verified that refreshing starts no exports, and recovered sign-in after an authentication failure. Existing store selection, report download, compilation percentage, routing, and scheduling checks passed.
- `node qa/check_lazada.mjs` passed all 18 BMS checks. New cases verified both reporting backends during refresh, updated the displayed warehouse name, handled an empty warehouse alias, and recovered sign-in and names after an expired session. Existing concurrent profile selection, report endpoints, authenticated XLSX downloads, filename rules, progress, and interval checks passed.

Report integration checks used local fixtures. Live production exports require testing with signed-in profiles. Version 0.6.1 previously passed the four-profile shutdown, restart, cookie retention, and legacy backup recovery checks.

See [known issues](KNOWN_ISSUES.md) for the repeated PDF download failure documented in earlier versions.
