# Changes

## 0.6.2 — 29 December 2026

- Added Refresh status beside the Mass Download sign-in status. It verifies the current profile's session and reloads Anchanto store and warehouse names or Lazada BMS warehouse names.
- The selected BMS warehouse name is displayed beneath its code.
- Refreshing after signing back in clears expired-session status. Cached names are cleared when authentication expires.

## 0.6.1 — 28 December 2026

- Added a searchable Download profiles dropdown with checkboxes, Select all, and Clear. The selected reports apply to the checked profiles.
- Up to three Lazada profiles run concurrently, with reports within each profile processed sequentially.
- Session encryption and file writes run in the background. Closing finishes automatically after the final saves, with remaining saves shown in the title bar.
- Corrected Windows data paths so WebView2 can persist cookies. Older cookie backups are recovered when the browser cookie database is missing.

## 0.6.0 — 27 December 2026

- Added Lazada BMS to Mass Download with all five report types, warehouse lookup, profile checkboxes, and a shared report selection for selected profiles.
- Each profile uses its own HttpOnly session cookies. BMS and AIC health checks run before exports, and scheduled session checks refresh browser cookies.
- Lazada exports run sequentially, display compilation percentages, retain original XLSX filenames, and follow the existing filename rules and Save As preferences.
- Expired sessions pause their schedules. Failed report jobs leave the remaining reports and profiles available to run.

## 0.5.2 — 22 December 2026

- Mass Download displays the compile percentage reported by Anchanto.
- Store selection supports search and checkboxes, with selections preserved when filtering.

## 0.5.1 — 22 December 2026

- Mass Download now reuses the profile’s open OMS tab and its tab-local sign-in data.
- Report lookup distinguishes missing sign-in data from an authentication rejection by Anchanto.

## 0.5.0 — 22 December 2026

- Added Mass Download for L’Oréal Vietnam Anchanto OMS, with report selection, store and warehouse lookup, and an interval per profile.
- Added runs across selected profiles. Each run uses that profile’s own WebView2 session, tracks Bulk Activities, and sends completed files through the workspace download rules.
- Added the fanned-deck logo to the app and its Windows executable and taskbar icon.

## 0.4.0 — 2 December 2026

- Moved download notifications into a native child view above website views, with dismissal, an eight-second timeout, and a View downloads action. Download paths are visible in the progress panel.
- Added conditional download management with saved filename-text/folder rules, editing, deletion, and adjustable priority. Matching is case-insensitive and the first match wins. Unmatched files always open Save As while rules are enabled.
- Unified download completion and progress handling through native operation events.
- Reduced sync protocol work by installing the resolver once per document, reusing validated hover positions, dropping redundant queued hovers for the same clicked control, and submitting mouse press/release together.
- Retained profile IDs/storage and previous download preferences. Old workspaces start with conditional management off.
- Documented an unresolved repeated-PDF-download failure also reproduced with version 0.3.0.

## 0.3.0 — 28 November 2026

- Added profile icon abbreviations of up to three displayed characters and drag/drop profile ordering, with persistent IDs and login storage.
- Added a reusable custom-service tile editor beside the built-in services. Service Name and Home URL persist across restarts.
- Added a live download indicator and progress panel with received/total bytes and completion/interruption status.
- Added compact top-pane mode that hides the title/tab rows, retains the address controls, and resizes browser content immediately.
- Reworked sync control matching, offscreen scrolling, hit testing, trusted email replacement, pointer button state, and release handling during navigation. Sync reports skipped actions instead of silently ignoring them.
- Added an explicit per-session password-field synchronization option, off by default and never persisted. Card and one-time-code fields remain excluded.

## 0.2.0 — 27 November 2026

- Added multiple tabs per profile, sharing the profile's session storage. Popup links and `window.open` use same-profile tabs; opener and close behavior are preserved. Tab layouts survive restart.
- Added an app-controlled download folder and an ask-before-saving toggle. Automatic saves preserve existing files with numbered names.
- Added explicit source/target tab selection for synchronized hover, click, typing, selected keys, scrolling, and popup actions on matching pages. Stop/pause controls and protected-field exclusions are visible in the interface.
- Added a collapsible left navigation pane with persistent state and immediate browser-area resizing.
- Preserved existing profile data and settings through migration. No administrator installation or activation key is required.

## 0.1.0 — 25 November 2026

Initial portable Windows multi-account browser with isolated persistent profiles, account management, mute/sleep controls, optional workspace locking, and a basic common-host blocker.
