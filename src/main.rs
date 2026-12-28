#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod browser;
mod download;
mod lazada;
mod lazada_http;
mod mass;
mod model;
mod notification;
mod report_file;
mod session;
mod snapshot_queue;
mod sync;

use model::{Account, Settings};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    platform::windows::WindowExtWindows,
    window::{Window, WindowBuilder},
};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW, PostMessageW, WM_PAINT},
    },
    core::{HSTRING, w},
};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

enum AppEvent {
    SyncInput {
        tab: String,
        origin: String,
        body: String,
    },
    SyncResult {
        tab: String,
        epoch: u64,
        result: Result<(), String>,
    },
    Notification(String),
    Mass(mass::Event),
    MassTabNavigated(String),
    CloseTab(String),
    DownloadProgress {
        id: String,
        received: u64,
        total: Option<u64>,
        status: String,
    },
    Download {
        id: String,
        args: ICoreWebView2DownloadStartingEventArgs,
        deferral: ICoreWebView2Deferral,
    },
    Warning(String),
    Command(String),
    Page {
        id: String,
        url: String,
        title: Option<String>,
    },
    Popup {
        id: String,
        args: ICoreWebView2NewWindowRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
        environment: ICoreWebView2Environment,
    },
}
struct App {
    browsers: HashMap<String, browser::Browser>,
    shell: WebView,
    notification: notification::Notification,
    mass: mass::Manager,
    lazada: lazada::Manager,
    window: Window,
    settings: Settings,
    directory: PathBuf,
    proxy: EventLoopProxy<AppEvent>,
    locked: bool,
    overlay: bool,
    sync_selection: sync::Selection,
    sync_epoch: Arc<AtomicU64>,
    sync_ready: bool,
    sync_feedback: HashMap<String, Value>,
    sync_dirty: bool,
    snapshotting: snapshot_queue::SnapshotQueue,
    snapshot_sender: mpsc::Sender<(String, Result<(), String>)>,
    snapshot_receiver: mpsc::Receiver<(String, Result<(), String>)>,
    closing: bool,
    sleeping: HashSet<String>,
    last_snapshot: Instant,
    last_unlock: Option<Instant>,
    download_items: Vec<download::Record>,
    download_dirty: bool,
    last_download_ui: Instant,
    _shell_context: WebContext,
    _instance_lock: File,
}
impl App {
    fn config_path(&self) -> PathBuf {
        self.directory.join("accounts.json")
    }
    fn width(&self) -> f64 {
        if self.settings.sidebar_collapsed {
            72.
        } else {
            260.
        }
    }
    fn top(&self) -> f64 {
        if self.settings.top_compact { 48. } else { 128. }
    }
    fn resize_views(&self) {
        let bounds = browser::bounds(&self.window, self.width(), self.top());
        for b in self.browsers.values() {
            for t in &b.tabs {
                let _ = t.view.set_bounds(bounds);
            }
        }
    }
    fn save(&mut self) -> Result<(), String> {
        for (id, b) in &self.browsers {
            self.settings.open_tabs.insert(
                id.clone(),
                b.tabs
                    .iter()
                    .map(|t| model::SavedTab {
                        id: t.id.clone(),
                        url: if t.url == "about:blank" || model::normalize_url(&t.url).is_ok() {
                            t.url.clone()
                        } else {
                            self.settings
                                .accounts
                                .iter()
                                .find(|a| &a.id == id)
                                .map(|a| a.url.clone())
                                .unwrap_or_else(|| "about:blank".into())
                        },
                    })
                    .collect(),
            );
            self.settings
                .active_tabs
                .insert(id.clone(), b.active_tab.clone());
        }
        self.settings.save(&self.config_path())
    }
    fn error(&self, message: &str) {
        let arg = serde_json::to_string(message).unwrap();
        let _ = self
            .shell
            .evaluate_script(&format!("window.showError({arg})"));
    }
    fn send_state(&self) {
        let browser = self
            .settings
            .active
            .as_ref()
            .and_then(|id| self.browsers.get(id));
        let tab = browser.map(|b| b.active());
        let tabs = browser
            .map(|b| {
                b.tabs
                    .iter()
                    .map(|t| json!({"id":t.id,"title":t.title,"url":t.url}))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let candidates=self.browsers.iter().flat_map(|(id,b)|b.tabs.iter().map(move|t|json!({"id":t.id,"profile":id,"name":self.settings.accounts.iter().find(|a|&a.id==id).map(|a|&a.name),"title":t.title,"url":t.url}))).collect::<Vec<_>>();
        let state = json!({"accounts":self.settings.accounts,"active":self.settings.active,"theme":self.settings.theme,"locked":self.locked,"closing":self.closing,"has_password":self.settings.password_hash.is_some(),"version":env!("CARGO_PKG_VERSION"),"data_path":self.directory,"loaded":self.browsers.keys().collect::<Vec<_>>(),"current_url":tab.map(|t|&t.url),"current_title":tab.map(|t|&t.title),"tabs":tabs,"active_tab":browser.map(|b|&b.active_tab),"sync":self.sync_selection,"sync_candidates":candidates,"sync_ready":self.sync_ready,"sync_feedback":self.sync_feedback,"sidebar_collapsed":self.settings.sidebar_collapsed,"top_compact":self.settings.top_compact,"custom_services":self.settings.custom_services,"download_items":self.download_items,"mass":self.mass_state(),"downloads":{"directory":self.settings.downloads.directory.clone().unwrap_or_else(download::default_directory),"ask_where_to_save":self.settings.downloads.ask_where_to_save,"conditional_enabled":self.settings.downloads.conditional_enabled,"rules":self.settings.downloads.rules}});
        let _ = self
            .shell
            .evaluate_script(&format!("window.receiveState({state})"));
    }
    fn visibility(&self) {
        for (id, b) in &self.browsers {
            for tab in &b.tabs {
                let _ = tab.view.set_visible(
                    !self.locked
                        && !self.overlay
                        && self.settings.active.as_ref() == Some(id)
                        && tab.id == b.active_tab,
                );
                // Hidden target controllers must continue rendering to acknowledge native input.
                if !self.locked
                    && ((!self.overlay && self.sync_selection.targets.contains(&tab.id))
                        || self.mass_uses_tab(&tab.id))
                {
                    unsafe {
                        let _ = tab.view.controller().SetIsVisible(true);
                    }
                }
            }
        }
    }
    fn tab(&self, id: &str) -> Option<&browser::Tab> {
        self.browsers
            .values()
            .flat_map(|b| &b.tabs)
            .find(|t| t.id == id)
    }
    fn stop_sync(&mut self) {
        self.sync_epoch.fetch_add(1, Ordering::Relaxed);
        self.sync_selection = sync::Selection::default();
        self.sync_ready = false;
        self.sync_feedback.clear();
        self.visibility();
        self.refresh_sync();
    }
    fn refresh_sync(&self) {
        for b in self.browsers.values() {
            for t in &b.tabs {
                sync::configure(
                    &t.view,
                    !self.locked
                        && !self.overlay
                        && !self.closing
                        && self.sync_selection.source.as_ref() == Some(&t.id),
                    self.sync_selection.include_passwords,
                );
            }
        }
    }
    fn close_tab(&mut self, id: &str) -> Result<(), String> {
        let profile = self
            .browsers
            .iter()
            .find(|(_, b)| b.tabs.iter().any(|t| t.id == id))
            .map(|(id, _)| id.clone())
            .ok_or("Tab was not found.")?;
        self.mass_cancel_tab(id);
        self.stop_sync();
        let a = self
            .settings
            .accounts
            .iter()
            .find(|a| a.id == profile)
            .ok_or("Profile was not found.")?
            .clone();
        let width = self.width();
        let top = self.top();
        let b = self.browsers.get_mut(&profile).unwrap();
        if b.tabs.len() == 1 {
            b.add_tab(
                &self.window,
                &a,
                "about:blank",
                self.proxy.clone(),
                width,
                top,
                None,
            )?;
        }
        let index = b.tabs.iter().position(|t| t.id == id).unwrap();
        b.tabs.remove(index);
        if b.active_tab == id {
            b.active_tab = b.tabs[index.min(b.tabs.len() - 1)].id.clone();
        }
        self.visibility();
        self.save()?;
        self.send_state();
        Ok(())
    }
    fn sync_input(&mut self, id: &str, origin: &str, body: &str) {
        if self.locked
            || self.overlay
            || self.closing
            || body.len() > 90000
            || self.sync_selection.source.as_deref() != Some(id)
        {
            return;
        }
        let Some(source) = self.tab(id) else {
            return;
        };
        let active = self
            .settings
            .active
            .as_ref()
            .and_then(|id| self.browsers.get(id))
            .map(|b| b.active_tab.as_str());
        if active != Some(id) {
            return;
        }
        let Ok(packet) = serde_json::from_str::<sync::Packet>(body) else {
            return;
        };
        if packet.token != source.sync_token
            || !sync::same_origin(origin, &packet.page)
            || !sync::same_origin(&source.url, origin)
            || !sync::valid(&packet.action)
        {
            return;
        }
        if let sync::Action::Ready { enabled } = packet.action {
            self.sync_ready = enabled;
            self.sync_dirty = true;
            return;
        }
        let key = sync::page_key(&packet.page);
        if key.is_none() {
            return;
        }
        let epoch = self.sync_epoch.load(Ordering::Relaxed);
        for target in &self.sync_selection.targets {
            let p = self.proxy.clone();
            let id = target.clone();
            let report = std::rc::Rc::new(move |result| {
                let _ = p.send_event(AppEvent::SyncResult {
                    tab: id.clone(),
                    epoch,
                    result,
                });
            });
            if let Some(tab) = self.tab(target) {
                if sync::page_key(&tab.url) != key {
                    report(Err("Target is on a different page.".into()));
                    continue;
                }
                if let Err(e) = sync::replay(
                    &tab.view,
                    packet.action.clone(),
                    tab.sync_queue.clone(),
                    self.sync_epoch.clone(),
                    epoch,
                    packet.page.clone(),
                    self.sync_selection.include_passwords,
                    report.clone(),
                ) {
                    report(Err(e));
                }
            }
        }
    }
    fn update_download(
        &mut self,
        id: &str,
        received: u64,
        total: Option<u64>,
        status: String,
        notify: bool,
    ) {
        if let Some(item) = self.download_items.iter_mut().find(|i| i.id == id) {
            let finished = matches!(status.as_str(), "complete" | "interrupted")
                && item.status != status
                && !matches!(
                    item.status.as_str(),
                    "complete" | "interrupted" | "canceled" | "failed"
                );
            item.received = received;
            item.total = total;
            if !matches!(item.status.as_str(), "canceled" | "failed") {
                item.status = status;
            }
            if finished && notify && !self.locked {
                let success = item.status == "complete";
                let message = if success {
                    format!(
                        "{}\n{}",
                        item.name,
                        item.path
                            .as_ref()
                            .and_then(|p| p.parent())
                            .map(|p| p.display().to_string())
                            .unwrap_or_default()
                    )
                } else {
                    format!("Download interrupted: {}", item.name)
                };
                self.notification
                    .show(&self.window, &message, success, &self.settings.theme);
            }
        }
        self.download_dirty = true;
    }
    fn download(
        &mut self,
        id: String,
        args: ICoreWebView2DownloadStartingEventArgs,
        deferral: ICoreWebView2Deferral,
    ) -> Result<(), String> {
        let result = (|| {
            if self.locked || self.closing {
                unsafe {
                    args.SetCancel(true).map_err(|e| e.to_string())?;
                }
                return Ok(());
            }
            let mut suggested = windows::core::PWSTR::null();
            unsafe {
                args.ResultFilePath(&mut suggested)
                    .map_err(|e| e.to_string())?;
            }
            let original = webview2_com::take_pwstr(suggested);
            let original = original.rsplit(['/', '\\']).next().unwrap_or("download");
            let name = download::filename(original);
            self.download_items.push(download::Record {
                id: id.clone(),
                name: name.clone(),
                path: None,
                received: 0,
                total: None,
                status: "waiting".into(),
            });
            self.send_state();
            let path = download::choose_target(&self.settings.downloads, original)?
                .map(|target| target.path);
            unsafe {
                if let Some(path) = path {
                    if let Some(item) = self.download_items.iter_mut().find(|i| i.id == id) {
                        item.name = path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into();
                        item.path = Some(path.clone());
                        item.status = "downloading".into();
                    }
                    args.SetResultFilePath(&HSTRING::from(path.as_os_str()))
                        .map_err(|e| e.to_string())?;
                    args.SetHandled(true).map_err(|e| e.to_string())?;
                } else {
                    if let Some(item) = self.download_items.iter_mut().find(|i| i.id == id) {
                        item.status = "canceled".into();
                    }
                    args.SetCancel(true).map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        })();
        if result.is_err() {
            if let Some(item) = self.download_items.iter_mut().find(|i| i.id == id) {
                item.status = "failed".into();
            }
            unsafe {
                let _ = args.SetCancel(true);
            }
        }
        unsafe {
            deferral.Complete().map_err(|e| e.to_string())?;
        }
        self.download_dirty = true;
        if let Err(error) = &result {
            if !self.locked {
                self.notification.show(
                    &self.window,
                    &format!("Download failed: {error}"),
                    false,
                    &self.settings.theme,
                );
            }
        }
        result
    }
    fn ensure_profile(&mut self, id: &str) -> Result<(), String> {
        let a = self
            .settings
            .accounts
            .iter()
            .find(|a| a.id == id)
            .ok_or("Account was not found.")?
            .clone();
        if !self.browsers.contains_key(id) {
            let b = browser::create(
                &self.window,
                &a,
                &self.directory.join("profiles").join(id),
                self.proxy.clone(),
                self.settings
                    .open_tabs
                    .get(id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]),
                self.settings.active_tabs.get(id).map(String::as_str),
                self.width(),
                self.top(),
            )?;
            self.browsers.insert(id.into(), b);
        }
        Ok(())
    }
    fn activate(&mut self, id: &str) -> Result<(), String> {
        if self.locked {
            return Err("Unlock the workspace first.".into());
        }
        self.stop_sync();
        self.sleeping.remove(id);
        self.mass_wake_profile(id);
        self.ensure_profile(id)?;
        self.settings.active = Some(id.into());
        self.visibility();
        self.save()?;
        self.send_state();
        Ok(())
    }
    fn active_view(&self) -> Result<&WebView, String> {
        self.settings
            .active
            .as_ref()
            .and_then(|id| self.browsers.get(id))
            .map(|b| &b.active().view)
            .ok_or_else(|| "Open an account first.".into())
    }
    fn snapshot(&mut self, id: &str, final_save: bool) -> Result<(), String> {
        if !self.snapshotting.request(id, final_save) {
            return Ok(());
        }
        if let Some(b) = self.browsers.get(id) {
            let sender = self.snapshot_sender.clone();
            let window_handle = self.window.hwnd();
            let cookie_id = id.to_string();
            let result = session::snapshot(
                &b.active().view,
                self.directory
                    .join("profiles")
                    .join(id)
                    .join("session.dpapi"),
                move |result| {
                    if sender.send((cookie_id.clone(), result)).is_ok() {
                        // Wake the owning UI thread without moving WebView2 COM objects to a worker.
                        let _ = unsafe { PostMessageW(Some(HWND(window_handle as *mut _)), WM_PAINT, WPARAM(0), LPARAM(0)) };
                    }
                },
            );
            if result.is_err() {
                self.snapshotting.completed(id);
            }
            result?;
        } else {
            self.snapshotting.completed(id);
        }
        Ok(())
    }
    fn snapshot_all(&mut self) {
        for id in self.browsers.keys().cloned().collect::<Vec<_>>() {
            if let Err(e) = self.snapshot(&id, self.closing) {
                self.closing = false;
                self.window.set_title("AccountDeck");
                self.error(&e);
            }
        }
        self.last_snapshot = Instant::now();
    }
    fn finish_snapshot(&mut self, id: String, result: Result<(), String>) {
        let again = self.snapshotting.completed(&id);
        if let Err(e) = result {
            self.closing = false;
            self.window.set_title("AccountDeck");
            if self.sleeping.remove(&id) && self.settings.active.is_none() {
                self.settings.active = Some(id);
            }
            self.visibility();
            self.send_state();
            self.error(&format!(
                "Could not save the browser session. The account remains open: {e}"
            ));
            return;
        }
        if again {
            if let Err(e) = self.snapshot(&id, false) {
                self.finish_snapshot(id, Err(e));
            }
            return;
        }
        if self.sleeping.remove(&id) {
            let _ = self.save();
            self.browsers.remove(&id);
            self.send_state();
        }
        self.update_close_title();
    }
    fn update_close_title(&self) {
        if self.closing {
            self.window.set_title(&format!("AccountDeck · Saving sessions · {} remaining", self.snapshotting.len()));
        }
    }
    fn begin_close(&mut self) -> Result<(), String> {
        if self.closing { return Ok(()); }
        self.save()?;
        self.stop_sync();
        self.mass_stop_all();
        self.closing = true;
        self.snapshot_all();
        self.update_close_title();
        self.send_state();
        Ok(())
    }
    fn lock(&mut self) -> Result<(), String> {
        if self.settings.password_hash.is_none() {
            return Err("Set a workspace password in settings first.".into());
        }
        self.stop_sync();
        self.mass_stop_all();
        self.locked = true;
        self.overlay = false;
        self.visibility();
        self.send_state();
        self.shell.focus().map_err(|e| e.to_string())
    }
    fn command(&mut self, body: &str) -> Result<(), String> {
        if body.len() > 32768 {
            return Err("Command too large.".into());
        }
        let v: Value = serde_json::from_str(body).map_err(|_| "Invalid command.")?;
        let op = v["op"].as_str().ok_or("Missing command.")?;
        let s = |key: &str| v[key].as_str().unwrap_or("");
        if self.closing {
            return Ok(());
        }
        if self.locked && !matches!(op, "ready" | "unlock") {
            return Err("Unlock the workspace first.".into());
        }
        match op {
            "quit" => {
                self.begin_close()?;
            }
            "ready" => {
                self.send_state();
            }
            "unlock" => {
                if self
                    .last_unlock
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
                {
                    return Err("Please wait a moment before trying again.".into());
                }
                self.last_unlock = Some(Instant::now());
                if !self.settings.verify_password(s("value")) {
                    return Err("The workspace password is incorrect.".into());
                }
                self.locked = false;
                self.overlay = false;
                if let Some(id) = self.settings.active.clone() {
                    self.activate(&id)?;
                }
                self.visibility();
                self.send_state();
            }
            "overlay" => {
                self.overlay = v["visible"].as_bool().unwrap_or(false);
                if self.overlay {
                    self.sync_epoch.fetch_add(1, Ordering::Relaxed);
                }
                self.visibility();
                self.refresh_sync();
            }
            "add" => {
                let mut a = Account::new(s("name"), s("url"), s("group"), s("color"))?;
                a.abbreviation = s("abbreviation").into();
                a.validate()?;
                let id = a.id.clone();
                self.settings.accounts.push(a);
                self.save()?;
                self.activate(&id)?;
            }
            "edit" => {
                let index = self
                    .settings
                    .accounts
                    .iter()
                    .position(|a| a.id == s("id"))
                    .ok_or("Account was not found.")?;
                let mut a = self.settings.accounts[index].clone();
                a.name = s("name").into();
                if let Some(abbr) = v["abbreviation"].as_str() {
                    a.abbreviation = abbr.into();
                }
                a.url = s("url").into();
                a.group = s("group").into();
                a.color = s("color").into();
                a.blocking = v["blocking"].as_bool().unwrap_or(a.blocking);
                a.notifications = v["notifications"].as_bool().unwrap_or(a.notifications);
                a.validate()?;
                if let Some(b) = self.browsers.get(&a.id) {
                    b.blocking
                        .store(a.blocking, std::sync::atomic::Ordering::Relaxed);
                    b.notifications
                        .store(a.notifications, std::sync::atomic::Ordering::Relaxed);
                }
                self.settings.accounts[index] = a;
            }
            "switch" => self.activate(s("id"))?,
            "duplicate" => {
                let mut a = self
                    .settings
                    .accounts
                    .iter()
                    .find(|a| a.id == s("id"))
                    .ok_or("Account was not found.")?
                    .clone();
                a.id = uuid::Uuid::new_v4().to_string();
                a.name = format!("{} copy", a.name.chars().take(95).collect::<String>());
                a.pinned = false;
                let id = a.id.clone();
                self.settings.accounts.push(a);
                self.save()?;
                self.activate(&id)?;
            }
            "delete" => {
                let id = s("id");
                if self.snapshotting.contains(id) {
                    return Err(
                        "This profile is being saved. Try deleting it again in a moment.".into(),
                    );
                }
                if !self.settings.accounts.iter().any(|a| a.id == id) {
                    return Err("Account was not found.".into());
                }
                self.stop_sync();
                self.mass_forget(id);
                self.browsers.remove(id);
                self.settings.open_tabs.remove(id);
                self.settings.active_tabs.remove(id);
                self.settings.accounts.retain(|a| a.id != id);
                if self.settings.active.as_deref() == Some(id) {
                    self.settings.active = self.settings.accounts.first().map(|a| a.id.clone());
                }
                self.save()?;
                let path = self.directory.join("profiles").join(id);
                if path.exists() {
                    let trash = self.directory.join("deleted");
                    fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
                    if fs::rename(&path, trash.join(id)).is_err() {
                        fs::write(path.join(".deleted"), b"").map_err(|e| e.to_string())?;
                    }
                }
                if let Some(id) = self.settings.active.clone() {
                    self.activate(&id)?;
                }
                self.visibility();
            }
            "sleep" => {
                let id = s("id");
                if !self.browsers.contains_key(id) {
                    return Ok(());
                }
                self.stop_sync();
                self.mass_pause_profile(id);
                self.sleeping.insert(id.into());
                if let Err(e) = self.snapshot(id, true) {
                    self.sleeping.remove(id);
                    return Err(e);
                }
                if self.settings.active.as_deref() == Some(id) {
                    self.settings.active = None;
                }
                self.visibility();
            }
            "pin" | "mute" | "reorder" => {
                let i = self
                    .settings
                    .accounts
                    .iter()
                    .position(|a| a.id == s("id"))
                    .ok_or("Account was not found.")?;
                match op {
                    "pin" => self.settings.accounts[i].pinned = !self.settings.accounts[i].pinned,
                    "mute" => {
                        let a = &mut self.settings.accounts[i];
                        a.muted = !a.muted;
                        if let Some(b) = self.browsers.get(&a.id) {
                            browser::mute(&b.active().view, a.muted)?;
                        }
                    }
                    _ => {
                        let j = if s("direction") == "up" {
                            i.saturating_sub(1)
                        } else {
                            (i + 1).min(self.settings.accounts.len() - 1)
                        };
                        self.settings.accounts.swap(i, j);
                    }
                }
            }
            "profile_move" => {
                self.settings
                    .move_profile(s("id"), s("target"), s("position") == "after")?
            }
            "top_compact" => {
                self.settings.top_compact =
                    v["value"].as_bool().unwrap_or(!self.settings.top_compact);
                self.resize_views();
            }
            "service_save" => {
                let mut service = model::ServicePreset::new(s("name"), s("url"))?;
                if !s("id").is_empty() {
                    let index = self
                        .settings
                        .custom_services
                        .iter()
                        .position(|p| p.id == s("id"))
                        .ok_or("Saved service was not found.")?;
                    service.id = s("id").into();
                    self.settings.custom_services[index] = service;
                } else {
                    if self.settings.custom_services.len() >= 1000 {
                        return Err("Too many saved services.".into());
                    }
                    self.settings.custom_services.push(service);
                }
            }
            "tab_new" => {
                self.stop_sync();
                let profile = self
                    .settings
                    .active
                    .clone()
                    .ok_or("Open a profile first.")?;
                let a = self
                    .settings
                    .accounts
                    .iter()
                    .find(|a| a.id == profile)
                    .unwrap()
                    .clone();
                let width = self.width();
                let top = self.top();
                let url = if s("url").is_empty() {
                    a.url.clone()
                } else {
                    model::normalize_url(s("url"))?
                };
                self.browsers
                    .get_mut(&profile)
                    .ok_or("Profile is asleep.")?
                    .add_tab(&self.window, &a, &url, self.proxy.clone(), width, top, None)?;
                self.visibility();
            }
            "tab_activate" => {
                self.stop_sync();
                let b = self
                    .settings
                    .active
                    .as_ref()
                    .and_then(|id| self.browsers.get_mut(id))
                    .ok_or("Open a profile first.")?;
                if !b.tabs.iter().any(|t| t.id == s("id")) {
                    return Err("Tab was not found.".into());
                }
                b.active_tab = s("id").into();
                self.visibility();
            }
            "tab_close" => self.close_tab(s("id"))?,
            "sidebar" => {
                self.settings.sidebar_collapsed = v["collapsed"]
                    .as_bool()
                    .unwrap_or(!self.settings.sidebar_collapsed);
                let bounds = browser::bounds(&self.window, self.width(), self.top());
                for b in self.browsers.values() {
                    for t in &b.tabs {
                        let _ = t.view.set_bounds(bounds);
                    }
                }
            }
            "mass_save" | "mass_lookup" | "mass_run" | "mass_run_selected" | "mass_stop" => {
                self.mass_command(op, &v)?;
            }
            "download_choose" => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_directory(
                        self.settings
                            .downloads
                            .directory
                            .clone()
                            .unwrap_or_else(download::default_directory),
                    )
                    .pick_folder()
                {
                    self.settings.downloads.directory = Some(path);
                }
            }
            "download_rule_choose" => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_directory(download::default_directory())
                    .pick_folder()
                {
                    let value = serde_json::to_string(&path).unwrap();
                    let _ = self
                        .shell
                        .evaluate_script(&format!("window.setRuleFolder?.({value})"));
                }
            }
            "download_conditional" => {
                self.settings.downloads.conditional_enabled =
                    v["enabled"].as_bool().unwrap_or(false)
            }
            "download_rule_save" => {
                let id = if s("id").is_empty() {
                    uuid::Uuid::new_v4().to_string()
                } else {
                    s("id").into()
                };
                let mut rule = model::DownloadRule {
                    id,
                    value: s("value").into(),
                    directory: PathBuf::from(s("directory")),
                };
                rule.validate()?;
                if s("id").is_empty() {
                    if self.settings.downloads.rules.len() >= 256 {
                        return Err("Too many download rules.".into());
                    }
                    self.settings.downloads.rules.push(rule);
                } else {
                    let item = self
                        .settings
                        .downloads
                        .rules
                        .iter_mut()
                        .find(|r| r.id == s("id"))
                        .ok_or("Download rule was not found.")?;
                    *item = rule;
                }
            }
            "download_rule_delete" => self.settings.downloads.rules.retain(|r| r.id != s("id")),
            "download_rule_move" => {
                let i = self
                    .settings
                    .downloads
                    .rules
                    .iter()
                    .position(|r| r.id == s("id"))
                    .ok_or("Download rule was not found.")?;
                let j = if s("direction") == "up" {
                    i.saturating_sub(1)
                } else {
                    (i + 1).min(self.settings.downloads.rules.len() - 1)
                };
                self.settings.downloads.rules.swap(i, j);
            }
            "download_settings" => {
                let path = PathBuf::from(s("directory"));
                if !path.as_os_str().is_empty() && !path.is_absolute() {
                    return Err("Download folder must be an absolute path.".into());
                }
                self.settings.downloads.directory = if path.as_os_str().is_empty() {
                    None
                } else {
                    Some(path)
                };
                self.settings.downloads.ask_where_to_save = v["ask"].as_bool().unwrap_or(true);
            }
            "sync_stop" => self.stop_sync(),
            "sync_start" => {
                let source = self
                    .settings
                    .active
                    .as_ref()
                    .and_then(|id| self.browsers.get(id))
                    .map(|b| b.active_tab.clone())
                    .ok_or("Open a source tab first.")?;
                let key = sync::page_key(&self.tab(&source).unwrap().url)
                    .ok_or("Sync needs an HTTP or HTTPS page.")?;
                let targets = v["targets"]
                    .as_array()
                    .ok_or("Select target tabs.")?
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<HashSet<_>>();
                if targets.is_empty() {
                    return Err("Select at least one target tab.".into());
                }
                if targets.iter().any(|id| {
                    id == &source
                        || self
                            .tab(id)
                            .is_none_or(|t| sync::page_key(&t.url).as_ref() != Some(&key))
                }) {
                    return Err("Choose open tabs on the same site and page as the source.".into());
                }
                self.stop_sync();
                self.sync_selection = sync::Selection {
                    source: Some(source),
                    targets: targets.into_iter().collect(),
                    include_passwords: v["include_passwords"].as_bool().unwrap_or(false),
                };
                self.visibility();
                self.refresh_sync();
            }
            "navigate" => {
                let url = model::normalize_url(s("url"))?;
                self.active_view()?
                    .load_url(&url)
                    .map_err(|e| e.to_string())?;
            }
            "home" => {
                let a = self
                    .settings
                    .accounts
                    .iter()
                    .find(|a| Some(&a.id) == self.settings.active.as_ref())
                    .ok_or("Open an account first.")?;
                self.active_view()?
                    .load_url(&a.url)
                    .map_err(|e| e.to_string())?;
            }
            "back" => unsafe {
                self.active_view()?
                    .webview()
                    .GoBack()
                    .map_err(|e| e.to_string())?;
            },
            "forward" => unsafe {
                self.active_view()?
                    .webview()
                    .GoForward()
                    .map_err(|e| e.to_string())?;
            },
            "reload" => self.active_view()?.reload().map_err(|e| e.to_string())?,
            "zoom" => {
                let zoom = v["value"]
                    .as_f64()
                    .filter(|z| z.is_finite())
                    .ok_or("Invalid zoom.")?
                    .clamp(0.25, 3.0);
                if let Some(b) = self
                    .settings
                    .active
                    .as_ref()
                    .and_then(|id| self.browsers.get(id))
                {
                    for t in &b.tabs {
                        t.view.zoom(zoom).map_err(|e| e.to_string())?;
                    }
                }
                if let Some(a) = self
                    .settings
                    .accounts
                    .iter_mut()
                    .find(|a| Some(&a.id) == self.settings.active.as_ref())
                {
                    a.zoom = zoom;
                }
            }
            "theme" => {
                if !matches!(s("value"), "light" | "dark") {
                    return Err("Invalid theme.".into());
                }
                self.settings.theme = s("value").into();
            }
            "password" => self.settings.set_password(s("value"))?,
            "lock" => self.lock()?,
            "devtools" => self.active_view()?.open_devtools(),
            "export" => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("AccountDeck-accounts.json")
                    .add_filter("Account list", &["json"])
                    .save_file()
                {
                    fs::write(path, self.settings.metadata_json()?).map_err(|e| e.to_string())?;
                }
            }
            "import" => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Account list", &["json"])
                    .pick_file()
                {
                    if fs::metadata(&path).map_err(|e| e.to_string())?.len() > 4 * 1024 * 1024 {
                        return Err("Account list exceeds 4 MB.".into());
                    }
                    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
                    self.settings.import_metadata(&text)?;
                }
            }
            "open_data" => {
                std::process::Command::new("explorer.exe")
                    .arg(&self.directory)
                    .spawn()
                    .map_err(|e| e.to_string())?;
            }
            _ => return Err("Unknown command.".into()),
        }
        if !matches!(op, "ready" | "overlay" | "unlock") {
            self.save()?;
            self.send_state();
        }
        Ok(())
    }
    fn popup(
        &mut self,
        id: String,
        args: ICoreWebView2NewWindowRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
        environment: ICoreWebView2Environment,
    ) -> Result<(), String> {
        let result = (|| {
            if self.locked || self.closing {
                return Ok(());
            }
            let syncing = self.sync_selection.source.is_some();
            let a = self
                .settings
                .accounts
                .iter()
                .find(|a| a.id == id)
                .ok_or("Profile was not found.")?
                .clone();
            let width = self.width();
            let top = self.top();
            let b = self.browsers.get_mut(&id).ok_or("Profile is asleep.")?;
            let previous_tab = b.active_tab.clone();
            let tab = b.add_tab(
                &self.window,
                &a,
                "about:blank",
                self.proxy.clone(),
                width,
                top,
                Some(environment),
            )?;
            unsafe {
                args.SetNewWindow(&b.tabs.iter().find(|t| t.id == tab).unwrap().view.webview())
                    .map_err(|e| e.to_string())?;
                args.SetHandled(true).map_err(|e| e.to_string())?;
            }
            if syncing {
                b.active_tab = previous_tab;
            }
            self.visibility();
            self.save()?;
            self.send_state();
            Ok(())
        })();
        unsafe {
            deferral.Complete().map_err(|e| e.to_string())?;
        }
        result
    }
}
fn main() {
    if let Err(error) = run() {
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(error),
                w!("AccountDeck"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

fn cleanup_deleted(directory: &std::path::Path, settings: &Settings) {
    // Only UUID-named directories explicitly removed through this application's UI.
    // Never follow a junction/symlink or remove a still-configured profile.
    let Ok(workspace) = fs::canonicalize(directory) else {
        return;
    };
    for root in [directory.join("deleted"), directory.join("profiles")] {
        let Ok(root_metadata) = fs::symlink_metadata(&root) else {
            continue;
        };
        if root_metadata.file_attributes() & 0x400 != 0 {
            continue;
        }
        let Ok(resolved_root) = fs::canonicalize(&root) else {
            continue;
        };
        if resolved_root.parent() != Some(workspace.as_path()) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if uuid::Uuid::parse_str(&name).is_err()
                || settings.accounts.iter().any(|a| a.id == name)
            {
                continue;
            }
            let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
                continue;
            }
            if root.file_name().is_some_and(|n| n == "profiles")
                && !entry.path().join(".deleted").is_file()
            {
                continue;
            }
            let Ok(resolved) = fs::canonicalize(entry.path()) else {
                continue;
            };
            let Ok(expected_parent) = fs::canonicalize(&root) else {
                continue;
            };
            if resolved.parent() == Some(expected_parent.as_path()) {
                let _ = fs::remove_dir_all(resolved);
            }
        }
    }
}
fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut directory = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                directory = Some(PathBuf::from(
                    args.next().ok_or("--data-dir needs a folder.")?,
                ))
            }
            "--version" => {
                println!("AccountDeck {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ => return Err(format!("Unknown option: {arg}")),
        }
    }
    let directory = directory.unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.join("AccountDeck-data")))
            .unwrap_or_else(|| {
                model::data_dir().unwrap_or_else(|_| PathBuf::from("AccountDeck-data"))
            })
    });
    fs::create_dir_all(&directory).map_err(|e|format!("Cannot create the data folder: {e}. Put AccountDeck in a writable folder or use --data-dir."))?;
    let directory = dunce::canonicalize(directory).map_err(|e| e.to_string())?;
    let instance = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .share_mode(0)
        .open(directory.join("instance.lock"))
        .map_err(
            |_| "This AccountDeck workspace is already open, or its data folder is not writable.",
        )?;
    let settings = Settings::load(&directory.join("accounts.json"))?;
    cleanup_deleted(&directory, &settings);
    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows};
    let icon = tao::window::Icon::from_resource(101, None).ok();
    let window = WindowBuilder::new()
        .with_window_icon(icon.clone())
        .with_taskbar_icon(icon)
        .with_title("AccountDeck")
        .with_inner_size(LogicalSize::new(1280., 840.))
        .with_min_inner_size(LogicalSize::new(900., 600.))
        .build(&event_loop)
        .map_err(|e| e.to_string())?;
    let mut context = WebContext::new(Some(directory.join("shell")));
    let p = proxy.clone();
    let mut shell_builder = WebViewBuilder::new_with_web_context(&mut context);
    if let Some(port) = browser::qa_port(None) {
        shell_builder = shell_builder.with_additional_browser_args(format!(
            "--remote-debugging-address=127.0.0.1 --remote-debugging-port={port}"
        ));
    }
    let shell = shell_builder
        .with_custom_protocol("accountdeck".into(), |_, request| {
            let (status, mime, body): (u16, &str, &[u8]) = match request.uri().path() {
                "/index.html" => (
                    200,
                    "text/html; charset=utf-8",
                    include_bytes!("shell.html"),
                ),
                "/logo.svg" => (
                    200,
                    "image/svg+xml",
                    include_bytes!("../assets/accountdeck.svg"),
                ),
                "/mass.js" => (
                    200,
                    "text/javascript; charset=utf-8",
                    include_bytes!("mass_ui.js"),
                ),
                _ => (404, "text/plain", b""),
            };
            wry::http::Response::builder()
                .status(status)
                .header("Content-Type", mime)
                .body(std::borrow::Cow::Borrowed(body))
                .unwrap()
        })
        .with_url("accountdeck://localhost/index.html")
        .with_devtools(cfg!(debug_assertions))
        .with_navigation_handler(|url| {
            url == "http://accountdeck.localhost/index.html" || url == "about:blank"
        })
        .with_ipc_handler(move |request| {
            if request.uri().scheme_str() == Some("http")
                && request.uri().host() == Some("accountdeck.localhost")
                && request.uri().path() == "/index.html"
            {
                let _ = p.send_event(AppEvent::Command(request.body().clone()));
            }
        })
        .build(&window)
        .map_err(|e| format!("Cannot start WebView2: {e}"))?;
    let notification = notification::Notification::new(&window, &shell, proxy.clone())?;
    let locked = settings.password_hash.is_some();
    let (snapshot_sender, snapshot_receiver) = mpsc::channel();
    let mut app = App {
        browsers: HashMap::new(),
        shell,
        notification,
        mass: mass::Manager::default(),
        lazada: lazada::Manager::default(),
        window,
        settings,
        directory,
        proxy,
        locked,
        overlay: false,
        sync_selection: sync::Selection::default(),
        sync_epoch: Arc::new(AtomicU64::new(0)),
        sync_ready: false,
        sync_feedback: HashMap::new(),
        sync_dirty: false,
        snapshotting: snapshot_queue::SnapshotQueue::default(),
        snapshot_sender,
        snapshot_receiver,
        closing: false,
        sleeping: HashSet::new(),
        last_snapshot: Instant::now(),
        last_unlock: None,
        download_items: Vec::new(),
        download_dirty: false,
        last_download_ui: Instant::now(),
        _shell_context: context,
        _instance_lock: instance,
    };
    if !locked {
        if let Some(id) = app.settings.active.clone() {
            if let Err(e) = app.activate(&id) {
                app.error(&e);
            }
        }
    }
    event_loop.run(move |event, _target, control| {
        *control = ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(1));
        match event {
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id == app.window.id() {
                    if let Err(error) = app.begin_close() { app.error(&error); }
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. },
                ..
            } if window_id == app.window.id() => {
                for b in app.browsers.values() {
                    for tab in &b.tabs{let _ = tab.view.set_bounds(browser::bounds(&app.window,app.width(),app.top()));}
                }
            }
            Event::UserEvent(AppEvent::Command(body)) => {
                if let Err(e) = app.command(&body) {
                    app.error(&e);
                }
            }
            Event::UserEvent(AppEvent::Mass(event)) => app.mass_event(event),
            Event::UserEvent(AppEvent::MassTabNavigated(tab)) => app.mass_cancel_tab(&tab),
            Event::UserEvent(AppEvent::Warning(message)) => app.error(&message),
            Event::UserEvent(AppEvent::Page{id,url,title})=>{
                for b in app.browsers.values_mut(){if let Some(t)=b.tabs.iter_mut().find(|t|t.id==id){if !url.is_empty()&&url!="about:blank"{t.url=url.clone();}if let Some(title)=title.as_ref(){t.title=title.clone();}break;}}
                app.refresh_sync();app.send_state();
            },
            Event::UserEvent(AppEvent::SyncInput{tab,origin,body})=>{
                if body.starts_with("{\"run\":") {
                    app.mass_tab_message(&tab, origin, body);
                } else {
                    app.sync_input(&tab,&origin,&body);
                }
            },
            Event::UserEvent(AppEvent::SyncResult{tab,epoch,result})=>{
                if app.sync_epoch.load(Ordering::Relaxed)==epoch {
                    let value=match result{Ok(())=>json!({"status":"synced"}),Err(reason)=>json!({"status":"skipped","reason":reason})};
                    if app.sync_feedback.get(&tab)!=Some(&value){app.sync_feedback.insert(tab,value);app.sync_dirty=true;}
                }
            },
            Event::UserEvent(AppEvent::CloseTab(id))=>{if let Err(e)=app.close_tab(&id){app.error(&e);}},
            Event::UserEvent(AppEvent::Download{id,args,deferral})=>{if let Err(e)=app.download(id,args,deferral){app.error(&e);}},
            Event::UserEvent(AppEvent::DownloadProgress{id,received,total,status})=>{
                app.update_download(&id, received, total, status, true);
            },
            Event::UserEvent(AppEvent::Notification(action))=>{
                app.notification.hide();
                if action=="downloads" && !app.locked {app.overlay=true;app.sync_epoch.fetch_add(1,Ordering::Relaxed);app.visibility();app.refresh_sync();let _=app.shell.evaluate_script("downloadsModal()");}
            },
            Event::UserEvent(AppEvent::Popup {
                id,
                args,
                deferral,
                environment,
            }) => {
                if let Err(e) = app.popup(id, args, deferral, environment) {
                    app.error(&e);
                }
            }
            _ => {}
        }
        while let Ok((id, result)) = app.snapshot_receiver.try_recv() {
            app.finish_snapshot(id, result);
        }
        app.mass_tick();
        app.notification.tick(&app.window,app.locked||app.overlay);
        if (app.download_dirty||app.sync_dirty)&&app.last_download_ui.elapsed()>=Duration::from_millis(150){
            app.send_state();app.download_dirty=false;app.sync_dirty=false;app.last_download_ui=Instant::now();
        }
        if app.closing {
            if app.snapshotting.is_empty() {
                app.browsers.clear();
                *control = ControlFlow::Exit;
            }
        } else if app.last_snapshot.elapsed() > Duration::from_secs(30) {
            app.snapshot_all();
        }
    });
}
