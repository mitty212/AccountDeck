# Validation record for 0.6.0

Validated on 27 December 2026 on Windows x64 with Microsoft Edge WebView2.

The executable is 2,877,952 bytes. Its SHA-256 is `ff4787634d9061b9c56ba1e4f6fe3d9872280b49f4ea43c00b38c65f94bb61cf`. The PE manifest declares version `0.6.0.0` and execution level `asInvoker`.

- `cargo test --locked` passed all 27 tests. New checks cover warehouse parameter encoding, report configuration, cookie domain/path/expiry boundaries, and server cookie rotation.
- `cargo build --release --locked` built the Windows x64 executable.
- `node qa/check_app.mjs` passed all 8 native interface checks against the final release executable.
- `node qa/check_lazada.mjs` passed all 15 checks against local BMS, AIC, and ICP fixtures. It verified native HttpOnly cookie access, warehouse lookup, all five exact export endpoints and their parameters, profile checkboxes, report subsets, isolated cookie rotation, sequential exports, compiling progress, authenticated XLSX transfers, original filenames, and first-match filename rules. Failures covered a failed task, a JSON response in place of a binary, HTTP 401, an authentication redirect, failed AIC health checks, an HTML sign-in response, and stopping a compiling run. A real one-minute schedule exercised report downloads and session keep-alive. Settings were checked for session values.
- `node qa/check_mass_download.mjs` passed all 8 Anchanto regression checks, including signed-in tab reuse, store search and selection, compilation percentages, two isolated profiles, original filenames, filename routing, a real one-minute schedule, and pausing after authentication rejection.
- `cargo build --example persistence_check --locked` and `python qa/check_persistence.py` passed. Cookies, HttpOnly session cookies, localStorage, and IndexedDB survived clean browser shutdown and process restart with profile isolation.

Lazada validation used local fixtures. Live seller sign-in, report permissions, and production exports require testing with the user's signed-in Lazada profiles. Earlier live Anchanto verification in 0.5.1 covered authenticated store and warehouse lookup.

See [known issues](KNOWN_ISSUES.md) for the repeated PDF download failure documented in earlier versions.
