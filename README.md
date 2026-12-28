# AccountDeck

A portable Windows x64 multi-account browser with a Rust host and an embedded HTML interface. It uses the installed Microsoft Edge WebView2 runtime. No installer, administrator access, account subscription, or activation key is used.

[Download Windows EXE](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck.exe) · [Portable ZIP](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-portable.zip) · [Source ZIP](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-source.zip) · [Validation](qa/VALIDATION.md) · [MIT license](LICENSE)

![AccountDeck workspace](docs/screenshot.png)

## Run

Double-click `AccountDeck.exe` from a folder you can write to. Click **Add account**, choose a service or enter a home URL, and give the account a name. Add the same site again for another independent login.

Keep the `AccountDeck-data` folder beside the executable. It holds account settings and a separate persistent browser profile for every account. Moving or replacing only the executable is safe if it stays next to the same data folder. To select another workspace:

```powershell
.\AccountDeck.exe --data-dir "G:\My Accounts"
```

On systems without WebView2, install Microsoft's Evergreen WebView2 runtime using its per-user option. The runtime is already present on the development computer. AccountDeck itself never requests elevation. Windows 10/11 x64 is the intended target; testing was on this Windows computer.

## Sessions and account controls

### Profiles, tabs, and pane controls

Set **Icon abbreviation** in account settings to show up to three characters on its icon. Leave it empty to use initials. Drag a profile above or below another profile to reorder the left navigation bar. Dropping into another group or the pinned section joins that section; profile IDs and login storage stay the same.

In **Add account**, click **+** beside the service tiles, enter **Service Name** and **Home URL**, then **Save service**. Saved tiles are reusable after restart. Right-click a custom tile to edit it.

Use **+** beside the tab strip to open another tab in the current profile. These tabs share that profile's login storage. Links and scripts that request another window open as tabs in the same profile, including sign-in popups that need their opener. Close tabs with **×**. Open tabs and the selected tab are remembered across restarts.

Use **« / »** at the top of the workspace to collapse or expand the left navigation pane. The browser area resizes immediately and remembers the pane state.

The **⌃ / ⌄** button beside the address bar narrows or expands the top pane. Narrow mode keeps the address/navigation row visible and hides the tab strip and title row. The browser immediately gains the space, and this preference survives restart. Expand to switch or add tabs.

### Downloads

Open **Workspace settings → Downloads** to choose a download folder and toggle **Ask where to save each download**. These are AccountDeck preferences, independent of Edge's organization-managed preference screen. When enabled, the app opens a Windows Save As dialog for each download. When disabled, files go to the selected folder and duplicate names receive a number. Operating-system permissions and mandatory security policies still apply.

Click **↓** beside the address bar for download progress, bytes received, and completed/interrupted results for this app session. Active downloads also show a percentage in the toolbar when the file size is known.

Open **Workspace settings → Conditional download management** and enable **Use filename rules**. Click **+ Add rule**, enter text to find in the default filename and choose a folder, then **Save rule**. Use **↑ / ↓** to change priority; Edit and Delete are available on each rule.

Matching is a case-insensitive literal substring search. The first matching rule saves automatically to its folder, creating the folder if needed and numbering duplicate filenames. When conditional management is enabled, an unmatched filename **always opens Save As**, regardless of the global automatic-save preference. Disabling conditional management restores the ordinary download-folder/ask-before-saving preferences. Rules and their order persist for the workspace.

Download completion/interruption notifications now use a native view above the website, with dismiss and **View downloads** actions. Opening a workspace dialog or locking the app hides the notification. [Rule controls](docs/download-rules.png) · [Notification over a website](docs/download-notification.png).

### Mass Download for Anchanto OMS

Add an **Anchanto OMS** profile and sign in on the website. Open **Mass Download** in the sidebar. Keep the signed-in OMS tab open so the report runner can use its current session. Choose a profile under **Settings and progress for**, click **Refresh status** to verify sign-in and reload store and warehouse names, then choose reports and select **Run this profile**. The first integration supports the L’Oréal Vietnam tenant at `lorealoms.anchanto.com` and covers New Orders, Unsynced Orders, Incoming Stocks, and WSL. Incoming Stocks checks In-Process and In-Transit separately and skips empty results. WSL can take several minutes to compile. Each report shows its percentage when Anchanto provides one. Use **Search stores** to filter the store checklist by name or ID. Checked stores stay selected as you search.

Set an **Interval in minutes** and **Save settings** to schedule that profile. Use 0 to turn scheduling off. The timer runs while AccountDeck is open and unlocked, and starts again when the run finishes. A signed-out or expired session pauses the schedule until you sign in and run again. Open the **Download profiles** dropdown, tick the OMS profiles you want, then choose **Download selected profiles**. Search, **Select all**, and **Clear** help manage the selection. The checked reports apply to every selected profile, with each profile using its own sign-in and saved filters.

Completed reports keep their Anchanto filenames and Excel extensions. AccountDeck applies the same conditional download rules and Save As behavior used for browser downloads. Anchanto may include unsynced orders from other stores, even when you select specific stores.

### Mass Download for Lazada BMS

Add a **Lazada BMS** profile and sign in to your seller account, then open BMS. Repeat for each seller account using a separate AccountDeck profile. Open **Mass Download**, choose **Lazada BMS** under **Website**, and choose a profile to configure its warehouse and intervals. **Refresh status** verifies BMS and AIC sign-in and retrieves the warehouses available to that account. The selected warehouse's name appears beneath its code. The default warehouse is `OMS-LAZADA-VN-W-1`. After signing back in to an expired profile, use **Refresh status** to check the renewed session and reload names.

Select any of the five reports using the checkboxes. Open **Download profiles**, tick the seller profiles you want, and choose **Download selected profiles**. Search, **Select all**, and **Clear** are available in the dropdown. Each selected profile uses its own session and saved warehouse. Use **Settings and progress for** to view or configure a profile, and **Run this profile** for an individual run.

The available reports are Quản lý SKU xử lý (Fulfilment SKU), Manage Platform Product (Online), Manage Multi Stock Allocation, Tồn kho thực tế (Export All), and Báo cáo thời gian lưu kho (Export SKU - Venture). Allocation and real-time inventory use the chosen warehouse. Inventory aging covers the account's venture.

Use **Interval in minutes** to schedule report runs. **Session check interval** defaults to 15 minutes and validates both Lazada reporting backends between runs. Set either interval to 0 to turn it off. Timers operate while AccountDeck is open and unlocked. Expired sessions pause automatic activity until you sign in and run again.

Up to three profiles download concurrently, with additional selected profiles queued. Reports within each profile run sequentially and show **Compiling · 62%** when Lazada supplies progress. AccountDeck waits for successful completion, downloads with that profile's cookies, validates the XLSX file signature, and saves using Lazada's original filename. Files follow the workspace's download folder, filename rules, and Save As settings. Duplicate filenames receive a number. Cookies are read from the isolated browser profile, and refreshed cookies return to its browser storage.

### Synchronizing profile tabs

1. Open the same page in each profile you want to control. The site origin and path must match; query strings can differ.
2. Select the source tab, click **Synchronize tabs** in the left pane, select target tabs, and click **Start sync**.
3. Hover, click, type, use supported special keys, or scroll in the source. Click **Stop sync** at the top to end mirroring.

Sync installs its matching helper once per document, avoids redundant hover work, and queues native mouse press/release together to reduce click delay. In a local four-profile repeated-click fixture, the median decreased from 30 ms in 0.3.0 to 11 ms in 0.4.0; real sites vary.

Only selected matching tabs receive actions. Typing supports Unicode, ordinary text fields, and matching contenteditable controls. During sync, links that open another tab do so in the background in each selected profile. Switching the source profile or tab, locking, sleeping, or closing tabs stops sync. Opening a workspace dialog pauses mirroring, and restarting the app leaves sync off.

Clicks and Enter may submit forms in every selected tab. Password fields are excluded by default. Enable **Include password fields** in the sync dialog to mirror password input for that sync session. The option resets when sync stops or the app restarts; typed values are not saved in settings or logs. Autocomplete-marked payment/one-time-code fields remain excluded. Covered, disabled, ambiguous, or different-page targets are skipped with a reason shown by the sync indicator. Embedded frames, drag gestures, and differing page layouts are not supported; complex site-specific editors may require manual use. Sync actions and typed text are not saved to an action log.

### Persistent sessions

Cookies, local storage, IndexedDB, cache, and browser-managed saved passwords belong to each profile and persist across normal app exits and Windows restarts. Session-only cookies are additionally saved in an encrypted snapshot every 30 seconds and on normal close, then restored before the next navigation. Encryption and snapshot writes run in the background. On closing, the title bar shows remaining saves, and AccountDeck exits when they finish. Snapshots use Windows DPAPI under the current Windows user; do not expect copying the data folder to another Windows user or computer to transfer working logins. Do not delete or rename the data folder if you want to keep sessions.

Websites control their own session expiry, sign-outs, two-factor authentication, and embedded-browser login restrictions. AccountDeck cannot prevent a site from requiring authentication again. The workspace interface does not store website passwords. Opted-in password synchronization holds action values in memory only. A sudden power loss or forced process kill can lose changes since the latest snapshot. This app does not automatically launch at Windows sign-in; open it again to resume.

Available without activation: multiple persistent accounts and tabs, custom home URLs, groups, pinning, ordering, independent duplicate accounts, per-account audio mute, notification pause, sleep/resume, navigation, zoom, configurable downloads, selected-tab action sync, custom profile abbreviations, drag ordering, saved service tiles, compact top controls, a collapsible sidebar, dark/light themes, metadata import/export, developer tools, and an Argon2 workspace password lock. Location/camera/microphone requests use the browser's normal permission prompts. Notification delivery also depends on Windows and website support.

The optional blocker covers a bundled set of common advertising/tracking hostnames. It is a basic domain blocker, not an equivalent of the original application's full filter-list engine. Turn it off for a site that stops working.

**Duplicate** copies an account's preferences into a new, signed-out profile. **Sleep** stops that account's browser while retaining its login data. **Delete** removes the account from the workspace and schedules removal of its local browser data at the next launch if Chromium still has files open; it does not delete an online account. Account-list exports contain settings only, not cookies, sessions, or passwords.

The workspace password locks the application's interface. It is not full-disk encryption or protection against someone who can modify the workspace files under your Windows login.

Keyboard shortcuts work when workspace controls have focus: Ctrl+T new tab, Ctrl+W close tab, Ctrl+L address, Ctrl+K account search, Ctrl+N add account, Ctrl+1–9 switch accounts. Embedded sites retain their own keyboard handling.

## Updating

Close the existing app, replace the executable, and keep the existing `AccountDeck-data` folder. Version 0.6.2 reads older settings and preserves existing profile storage while adding defaults for the new preferences.

## Build and verify

Install the Rust MSVC toolchain and Visual Studio C++ build tools, then:

```powershell
cargo test --locked
cargo build --release --locked
```

The executable is `target\release\accountdeck.exe`. The C runtime is linked statically and the application manifest requests `asInvoker` execution. Source is independent of the inspected vendor application; vendor code, images, fonts, license key, telemetry, store integration, updater, and marketing are not distributed.

A real WebView2 persistence test is provided in `qa/check_persistence.py`. It runs a local fixture, starts separate seed and verify processes, and checks profile isolation and encrypted cookie recovery without logging into third-party services. See `qa/VALIDATION.md` for the recorded validation results.

This is an independent implementation. Original vendor packages, recovered vendor sources, reverse-engineering evidence, browser profiles, credentials, and local test workspaces are excluded from this repository. A repeated-PDF-download failure remains under investigation; see [known issues](qa/KNOWN_ISSUES.md).

Full equivalence with the reference application and compatibility with every social service have not been established.
