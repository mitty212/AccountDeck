# Validation record for 0.6.1

Validated on 28 December 2026 on Windows x64 with Microsoft Edge WebView2.

The executable is 2,919,936 bytes. Its SHA-256 is `f052b8f2dd9d797a9fe5fbb8b63e436fe02c42c38f17c744d527d5c161298409`. The PE manifest declares version `0.6.1.0` and execution level `asInvoker`.

- `cargo test --locked` passed all 27 tests.
- `cargo build --release --locked` built the Windows x64 executable.
- `node qa/check_app.mjs` passed all 9 native interface checks against the final release executable, including a graceful quit after session saving.
- `node qa/check_lazada.mjs` passed all 16 checks against local BMS, AIC, and ICP fixtures. The dropdown retained multiple checked profiles across searches. Two selected profiles compiled concurrently, with sequential reports inside each profile and isolated cookie rotation. Checks also covered the five report endpoints, warehouse parameters, report subsets, XLSX validation, original filenames, folder rules, compilation percentages, expired sessions, scheduling, and stopping a run.
- `node qa/check_mass_download.mjs` passed all 8 Anchanto regression checks, including store search, selected stores, isolated sessions, compilation percentages, report filenames, folder rules, a real one-minute schedule, and authentication failure handling.
- `node qa/check_shutdown.mjs` passed all 6 checks across four isolated profiles. A debug-only 13-second write delay exercised closing during an in-flight periodic capture. The app stayed responsive beyond ten seconds, performed the final captures, and exited automatically. After complete browser shutdown, all four profiles retained their latest HttpOnly session cookies, persistent cookies, localStorage, and IndexedDB. The ordinary four-profile quit measured 284 ms in this fixture. An additional restart verified recovery from an older cookie backup when the cookie database was missing, and retention of newer database cookies when a stale backup was present.

Lazada checks used local fixtures. Live production exports require testing with signed-in seller profiles. Earlier live Anchanto verification covered authenticated store and warehouse lookup.

See [known issues](KNOWN_ISSUES.md) for the repeated PDF download failure documented in earlier versions.
