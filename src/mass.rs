use crate::{App, AppEvent, browser, download, report_file};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use url::Url;
use wry::{PageLoadEvent, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

const OMS_ORIGIN: &str = "https://lorealoms.anchanto.com";
const OMS_API: &str = "https://lorealoms-api.anchanto.com/api3/v1";
const MAX_JOBS: usize = 3;
const TASKS: &[&str] = &["wsl", "new_orders", "unsynced", "approve", "in_transit"];
const REPORTS: &[&str] = &["wsl", "new_orders", "unsynced", "incoming"];
const SESSION_READER: &str = include_str!("anchanto_session.js");
pub(crate) static SAVE_PROMPT: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub stores: Vec<u64>,
    pub warehouses: Vec<u64>,
    pub days_back: u32,
    pub interval_minutes: u32,
    pub reports: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            stores: vec![108, 109, 110],
            warehouses: vec![1],
            days_back: 15,
            interval_minutes: 0,
            reports: REPORTS.iter().map(|name| (*name).into()).collect(),
        }
    }
}

impl Config {
    pub fn validate(&mut self) -> Result<(), String> {
        for ids in [&mut self.stores, &mut self.warehouses] {
            if ids.len() > 250 || ids.iter().any(|id| *id == 0 || *id > 9_007_199_254_740_991) {
                return Err("Select at most 250 valid stores or warehouses.".into());
            }
            ids.sort_unstable();
            ids.dedup();
        }
        if self.days_back > 365 || self.interval_minutes > 10080 {
            return Err("Use 0–365 days and an interval of 0–10,080 minutes.".into());
        }
        if self.reports.is_empty()
            || self.reports.len() > REPORTS.len()
            || self
                .reports
                .iter()
                .any(|report| !REPORTS.contains(&report.as_str()))
        {
            return Err("Select at least one supported report.".into());
        }
        let orders_selected = self
            .reports
            .iter()
            .any(|r| r == "new_orders" || r == "unsynced");
        let stock_selected = self.reports.iter().any(|r| r == "wsl" || r == "incoming");
        if (orders_selected && self.stores.is_empty())
            || (stock_selected && self.warehouses.is_empty())
        {
            return Err("Select stores for order reports and warehouses for stock reports.".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Site {
    origin: String,
    api: String,
    test: bool,
}

impl Site {
    fn anchanto() -> Self {
        #[cfg(debug_assertions)]
        if browser::qa_port(None).is_some() {
            if let Ok(value) = std::env::var("ACCOUNTDECK_QA_MASS_ORIGIN") {
                if let Ok(url) = Url::parse(&value) {
                    if url.scheme() == "http" && url.host_str() == Some("127.0.0.1") {
                        let origin = url.origin().ascii_serialization();
                        let api_origin = std::env::var("ACCOUNTDECK_QA_MASS_API")
                            .ok()
                            .and_then(|value| Url::parse(&value).ok())
                            .filter(|url| {
                                url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
                            })
                            .map(|url| url.origin().ascii_serialization())
                            .unwrap_or_else(|| origin.clone());
                        return Self {
                            api: format!("{api_origin}/api3/v1"),
                            origin,
                            test: true,
                        };
                    }
                }
            }
        }
        Self {
            origin: OMS_ORIGIN.into(),
            api: OMS_API.into(),
            test: false,
        }
    }

    fn matches(&self, raw: &str) -> bool {
        Url::parse(raw).is_ok_and(|u| u.origin().ascii_serialization() == self.origin)
    }

    fn file(&self, raw: &str) -> Result<Url, String> {
        let url = Url::parse(raw).map_err(|_| "Invalid report file URL.")?;
        let path = url.path();
        let valid = if self.test {
            self.matches(raw) && path.starts_with("/files/")
        } else {
            let host = url.host_str().unwrap_or_default();
            let ordinary = matches!(
                host,
                "s3-ap-southeast-1.amazonaws.com" | "s3.ap-southeast-1.amazonaws.com"
            ) && path
                .starts_with("/lorealoms-production/production/report_attachment_reports/");
            let virtual_host = matches!(
                host,
                "lorealoms-production.s3-ap-southeast-1.amazonaws.com"
                    | "lorealoms-production.s3.ap-southeast-1.amazonaws.com"
                    | "lorealoms-production.s3.amazonaws.com"
            ) && path.starts_with("/production/report_attachment_reports/");
            url.scheme() == "https"
                && url.port_or_known_default() == Some(443)
                && (ordinary || virtual_host)
        };
        if !valid || !url.username().is_empty() || url.password().is_some() {
            return Err("The download URL is outside the configured Anchanto storage.".into());
        }
        Ok(url)
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct OptionItem {
    id: u64,
    name: String,
}

#[derive(Default, Serialize)]
struct Status {
    message: String,
    tasks: BTreeMap<String, String>,
    stores: Vec<OptionItem>,
    warehouses: Vec<OptionItem>,
    paused: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Lookup,
    Export,
}

impl Mode {
    fn key(self) -> &'static str {
        match self {
            Self::Lookup => "lookup",
            Self::Export => "export",
        }
    }
}

struct Job {
    run: String,
    view: Option<WebView>,
    tab: Option<String>,
    site: Site,
    mode: Mode,
    config: Config,
    started: Instant,
    script_started: bool,
    cancelled: Arc<AtomicBool>,
    pending_files: usize,
    file_keys: HashSet<String>,
    saved: usize,
    failed: usize,
    cancelled_files: usize,
    end: Option<End>,
}

#[derive(Default, Deserialize)]
struct End {
    error: Option<String>,
    #[serde(default)]
    skipped: usize,
    #[serde(default)]
    failed: usize,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Message {
    Task {
        key: String,
        status: String,
    },
    Options {
        stores: Vec<OptionItem>,
        warehouses: Vec<OptionItem>,
    },
    File {
        key: String,
        url: String,
        name: String,
    },
    End(End),
}

#[derive(Deserialize)]
struct Packet {
    run: String,
    event: Message,
}

pub enum Event {
    Probe {
        profile: String,
        tab: String,
        signed_in: bool,
    },
    Loaded {
        profile: String,
        run: String,
        url: String,
    },
    Script {
        profile: String,
        run: String,
        origin: String,
        body: String,
    },
    FilePath {
        file: String,
        path: std::path::PathBuf,
    },
    FileProgress {
        file: String,
        received: u64,
        total: Option<u64>,
        status: String,
    },
    FileDone {
        profile: String,
        run: String,
        key: String,
        file: String,
        result: Result<Option<u64>, String>,
    },
}

pub struct Manager {
    site: Site,
    sender: mpsc::Sender<Event>,
    receiver: mpsc::Receiver<Event>,
    jobs: HashMap<String, Job>,
    status: HashMap<String, Status>,
    ready: HashMap<String, (String, bool)>,
    next: HashMap<String, Instant>,
    queue: VecDeque<(String, Mode)>,
    last_probe: Option<Instant>,
    suspended: HashSet<String>,
}

impl Default for Manager {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            site: Site::anchanto(),
            sender,
            receiver,
            jobs: HashMap::new(),
            status: HashMap::new(),
            ready: HashMap::new(),
            next: HashMap::new(),
            queue: VecDeque::new(),
            last_probe: None,
            suspended: HashSet::new(),
        }
    }
}

impl App {
    fn mass_tab(&self, profile: &str) -> Option<&browser::Tab> {
        let browser = self.browsers.get(profile)?;
        let active = browser.active();
        if self.mass.site.matches(&active.url) {
            return Some(active);
        }
        browser
            .tabs
            .iter()
            .find(|tab| self.mass.site.matches(&tab.url))
    }

    pub fn mass_uses_tab(&self, tab: &str) -> bool {
        self.mass
            .jobs
            .values()
            .any(|job| job.end.is_none() && job.tab.as_deref() == Some(tab))
    }

    pub fn mass_cancel_tab(&mut self, tab: &str) {
        let profile = self.mass.jobs.iter().find_map(|(profile, job)| {
            (job.end.is_none() && job.tab.as_deref() == Some(tab)).then(|| profile.clone())
        });
        if let Some(profile) = profile {
            self.mass_stop(
                &profile,
                "The OMS tab closed or navigated. Open OMS before starting again.",
            );
        }
    }

    pub fn mass_tab_message(&mut self, tab: &str, origin: String, body: String) {
        let job = self
            .mass
            .jobs
            .iter()
            .find(|(_, job)| job.tab.as_deref() == Some(tab) && job.end.is_none());
        if let Some((profile, job)) = job {
            self.mass_event(Event::Script {
                profile: profile.clone(),
                run: job.run.clone(),
                origin,
                body,
            });
        }
    }

    fn mass_supported(&self, profile: &str) -> bool {
        self.settings.accounts.iter().any(|account| {
            account.id == profile
                && (self.mass.site.matches(&account.url)
                    || self.mass_tab(profile).is_some()
                    || self.settings.mass_download.contains_key(profile)
                    || self.settings.open_tabs.get(profile).is_some_and(|tabs| {
                        tabs.iter().any(|tab| self.mass.site.matches(&tab.url))
                    }))
        })
    }

    pub fn mass_state(&self) -> Value {
        let mut profiles: Vec<_> = self
            .settings
            .accounts
            .iter()
            .filter(|account| self.mass_supported(&account.id))
            .map(|account| {
                let key = &account.id;
                let config = self
                    .settings
                    .mass_download
                    .get(key)
                    .cloned()
                    .unwrap_or_default();
                let signed_in = self.mass_tab(key).and_then(|t| {
                    self.mass
                        .ready
                        .get(key)
                        .filter(|(id, _)| id == &t.id)
                        .map(|(_, signed_in)| *signed_in)
                });
                json!({
                    "id": key, "name": account.name, "provider": "anchanto", "config": config,
                    "signed_in": signed_in, "status": self.mass.status.get(key),
                    "running": self.mass.jobs.contains_key(key),
                    "refreshing": self.mass.jobs.get(key).is_some_and(|job| job.mode == Mode::Lookup)
                        || self.mass.queue.iter().any(|(id, mode)| id == key && *mode == Mode::Lookup),
                    "queued": self.mass.queue.iter().any(|(id, _)| id == key),
                    "sleeping": self.mass.suspended.contains(key)
                })
            })
            .collect();
        profiles.extend(self.lazada_state());
        json!({ "origin": OMS_ORIGIN, "profiles": profiles })
    }

    pub fn mass_command(&mut self, op: &str, value: &Value) -> Result<(), String> {
        if value["provider"].as_str() == Some("lazada") {
            return self.lazada_command(op, value);
        }
        let profile = value["id"].as_str().unwrap_or_default();
        if op == "mass_run_selected" {
            let ids = value["ids"].as_array().ok_or("Select OMS profiles.")?;
            let profiles: HashSet<_> = ids.iter().filter_map(Value::as_str).collect();
            if profiles.is_empty()
                || profiles.len() > 50
                || profiles.iter().any(|id| !self.mass_supported(id))
            {
                return Err("Select up to 50 Anchanto profiles.".into());
            }
            let reports: Option<Vec<String>> = value.get("reports").map(|reports| serde_json::from_value(reports.clone()))
                .transpose().map_err(|_| "Invalid report selection.")?;
            let mut updated = Vec::new();
            for id in &profiles {
                let mut config: Config = if value["id"].as_str() == Some(*id) && !value["config"].is_null() {
                    serde_json::from_value(value["config"].clone()).map_err(|_| "Invalid Mass Download settings.")?
                } else { self.settings.mass_download.get(*id).cloned().unwrap_or_default() };
                if let Some(reports) = &reports { config.reports = reports.clone(); }
                config.validate()?;
                updated.push((id.to_string(), config));
            }
            for (id, config) in updated { self.settings.mass_download.insert(id, config); }
            self.save()?;
            for id in profiles {
                self.mass_enqueue(id, Mode::Export);
            }
            return Ok(());
        }
        if !self.mass_supported(profile) {
            return Err("Open the supported Anchanto OMS site in this profile first.".into());
        }
        if op == "mass_stop" {
            self.mass_stop(
                profile,
                "Stopped. Exports already requested may finish in Bulk Activities.",
            );
            return Ok(());
        }
        if matches!(op, "mass_save" | "mass_run") && !value["config"].is_null() {
            let mut config: Config = serde_json::from_value(value["config"].clone())
                .map_err(|_| "Invalid Mass Download settings.")?;
            config.validate()?;
            self.settings.mass_download.insert(profile.into(), config);
            self.mass_reset_timer(profile);
            self.save()?;
        }
        match op {
            "mass_save" => {
                self.mass.status.entry(profile.into()).or_default().message =
                    "Report settings saved.".into();
            }
            "mass_run" => self.mass_enqueue(profile, Mode::Export),
            "mass_lookup" => self.mass_enqueue(profile, Mode::Lookup),
            _ => return Err("Unknown Mass Download command.".into()),
        }
        Ok(())
    }

    fn mass_reset_timer(&mut self, profile: &str) {
        if let Some(minutes) = self
            .settings
            .mass_download
            .get(profile)
            .map(|config| config.interval_minutes)
            .filter(|minutes| *minutes > 0)
        {
            self.mass.next.insert(
                profile.into(),
                Instant::now() + Duration::from_secs(u64::from(minutes) * 60),
            );
        } else {
            self.mass.next.remove(profile);
        }
    }

    fn mass_enqueue(&mut self, profile: &str, mode: Mode) {
        if self.mass.jobs.contains_key(profile)
            || self.mass.queue.iter().any(|(id, _)| id == profile)
        {
            return;
        }
        let status = self.mass.status.entry(profile.into()).or_default();
        if self.mass.suspended.contains(profile) {
            status.message = "Open the sleeping profile to resume Mass Download.".into();
            return;
        }
        status.message = "Queued".into();
        self.mass.queue.push_back((profile.into(), mode));
    }

    pub fn mass_pause_profile(&mut self, profile: &str) {
        self.lazada_pause(profile);
        self.mass.suspended.insert(profile.into());
        self.mass_stop(profile, "Paused while this profile is asleep.");
    }

    pub fn mass_wake_profile(&mut self, profile: &str) {
        self.lazada_wake(profile);
        if self.mass.suspended.remove(profile) {
            self.mass_reset_timer(profile);
        }
    }

    pub fn mass_forget(&mut self, profile: &str) {
        self.lazada_forget(profile);
        self.mass_stop(profile, "Profile removed.");
        self.settings.mass_download.remove(profile);
        self.mass.next.remove(profile);
        self.mass.ready.remove(profile);
        self.mass.status.remove(profile);
        self.mass.suspended.remove(profile);
    }

    pub fn mass_stop_all(&mut self) {
        self.lazada_stop_all();
        let profiles: Vec<_> = self
            .mass
            .jobs
            .keys()
            .chain(self.mass.queue.iter().map(|(id, _)| id))
            .cloned()
            .collect();
        for profile in profiles {
            self.mass_stop(&profile, "Stopped.");
        }
    }

    fn mass_stop(&mut self, profile: &str, message: &str) {
        if let Some(job) = self.mass.jobs.remove(profile) {
            job.cancelled.store(true, Ordering::Relaxed);
            if let Some(view) = job
                .tab
                .as_deref()
                .and_then(|tab| self.tab(tab))
                .map(|tab| &tab.view)
            {
                let nonce = serde_json::to_string(&job.run).unwrap();
                let _ = view.evaluate_script(&format!(
                    "window.__accountdeckReports?.get({nonce})?.abort()"
                ));
            }
        }
        self.mass.queue.retain(|(id, _)| id != profile);
        self.mass.status.entry(profile.into()).or_default().message = message.into();
        self.mass_reset_timer(profile);
        self.visibility();
    }

    pub fn mass_tick(&mut self) {
        self.lazada_tick();
        while let Ok(event) = self.mass.receiver.try_recv() {
            self.mass_event(event);
        }
        if self.locked || self.closing {
            return;
        }
        let now = Instant::now();
        if self
            .mass
            .last_probe
            .is_none_or(|at| now.duration_since(at) >= Duration::from_secs(4))
        {
            self.mass.last_probe = Some(now);
            for profile in self.browsers.keys() {
                if let Some(tab) = self.mass_tab(profile) {
                    let profile = profile.clone();
                    let tab_id = tab.id.clone();
                    let sender = self.mass.sender.clone();
                    let script = format!(
                        "location.origin==={}&&Boolean(({SESSION_READER})())",
                        serde_json::to_string(&self.mass.site.origin).unwrap()
                    );
                    let _ = tab
                        .view
                        .evaluate_script_with_callback(&script, move |result| {
                            let _ = sender.send(Event::Probe {
                                profile: profile.clone(),
                                tab: tab_id.clone(),
                                signed_in: result == "true",
                            });
                        });
                }
            }
        }
        let schedules: Vec<_> = self
            .settings
            .mass_download
            .iter()
            .filter(|(_, config)| config.interval_minutes > 0)
            .map(|(id, cfg)| (id.clone(), cfg.interval_minutes))
            .collect();
        let mut changed = false;
        for (id, minutes) in schedules {
            let due = *self
                .mass
                .next
                .entry(id.clone())
                .or_insert(now + Duration::from_secs(u64::from(minutes) * 60));
            if due <= now
                && !self.mass.jobs.contains_key(&id)
                && !self.mass.suspended.contains(&id)
                && !self
                    .mass
                    .status
                    .get(&id)
                    .is_some_and(|status| status.paused)
            {
                self.mass_reset_timer(&id);
                self.mass_enqueue(&id, Mode::Export);
                changed = true;
            }
        }
        let expired: Vec<_> = self
            .mass
            .jobs
            .iter()
            .filter(|(_, job)| {
                now.duration_since(job.started)
                    > Duration::from_secs(if job.script_started { 2700 } else { 45 })
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.mass_stop(&id, "Mass Download timed out.");
            changed = true;
        }
        while self.mass.jobs.len() < MAX_JOBS {
            let Some((profile, mode)) = self.mass.queue.pop_front() else {
                break;
            };
            if let Err(error) = self.mass_start(&profile, mode) {
                self.mass.status.entry(profile).or_default().message = error;
            }
            changed = true;
        }
        if changed {
            self.send_state();
        }
    }

    fn mass_start(&mut self, profile: &str, mode: Mode) -> Result<(), String> {
        self.ensure_profile(profile)?;
        let site = self.mass.site.clone();
        let run = uuid::Uuid::new_v4().to_string();
        let matching_tab = self
            .mass_tab(profile)
            .filter(|tab| tab.view.url().is_ok_and(|url| site.matches(&url)))
            .map(|tab| tab.id.clone());
        // A signed-in OMS tab can have tab-local state that a new document does not share.
        let view = if matching_tab.is_none() {
            Some(self.mass_background_view(profile, &run, &site)?)
        } else {
            None
        };
        let config = self
            .settings
            .mass_download
            .get(profile)
            .cloned()
            .unwrap_or_default();
        let status = self.mass.status.entry(profile.into()).or_default();
        status.tasks.clear();
        status.message = "Connecting to Anchanto".into();
        self.mass.jobs.insert(
            profile.into(),
            Job {
                run,
                view,
                tab: matching_tab.clone(),
                site,
                mode,
                config,
                started: Instant::now(),
                script_started: false,
                cancelled: Arc::new(AtomicBool::new(false)),
                pending_files: 0,
                file_keys: HashSet::new(),
                saved: 0,
                failed: 0,
                cancelled_files: 0,
                end: None,
            },
        );
        if mode == Mode::Export {
            self.mass_reset_timer(profile);
        }
        if matching_tab.is_some() {
            self.visibility();
            self.mass_launch_script(profile);
        }
        Ok(())
    }

    fn mass_background_view(
        &self,
        profile: &str,
        run: &str,
        site: &Site,
    ) -> Result<WebView, String> {
        let env = self.browsers[profile].active().view.environment();
        let (load_profile, load_run, load_proxy) =
            (profile.to_string(), run.to_string(), self.proxy.clone());
        let (ipc_profile, ipc_run, ipc_proxy) =
            (profile.to_string(), run.to_string(), self.proxy.clone());
        let policy = site.clone();
        let view = WebViewBuilder::new()
            .with_environment(env)
            .with_url(format!("{}/", site.origin))
            .with_visible(false)
            .with_focused(false)
            .with_bounds(browser::bounds(&self.window, self.width(), self.top()))
            .with_navigation_handler(move |url| url == "about:blank" || policy.matches(&url))
            .with_on_page_load_handler(move |event, url| {
                if matches!(event, PageLoadEvent::Finished) {
                    let _ = load_proxy.send_event(AppEvent::Mass(Event::Loaded {
                        profile: load_profile.clone(),
                        run: load_run.clone(),
                        url,
                    }));
                }
            })
            .with_ipc_handler(move |request| {
                let _ = ipc_proxy.send_event(AppEvent::Mass(Event::Script {
                    profile: ipc_profile.clone(),
                    run: ipc_run.clone(),
                    origin: request.uri().to_string(),
                    body: request.body().clone(),
                }));
            })
            .build_as_child(&self.window)
            .map_err(|_| "Could not open the OMS report session.")?;
        unsafe {
            let _ = view.controller().SetIsVisible(true);
        }
        Ok(view)
    }

    fn mass_launch_script(&mut self, profile: &str) {
        let Some(job) = self.mass.jobs.get_mut(profile) else {
            return;
        };
        job.script_started = true;
        let job = &self.mass.jobs[profile];
        let options = json!({
            "origin": job.site.origin, "api": job.site.api, "test": job.site.test,
            "config": job.config, "kind": job.mode.key(),
        });
        let origin = serde_json::to_string(&job.site.origin).unwrap();
        let nonce = serde_json::to_string(&job.run).unwrap();
        let script = format!(
            r#"if (location.origin === {origin}) {{
              const runs = window.__accountdeckReports ||= new Map();
              const controller = new AbortController();
              runs.set({nonce}, controller);
              const send = event => {{
                if (!controller.signal.aborted) window.ipc.postMessage(JSON.stringify({{ run: {nonce}, event }}));
              }};
              ({})({options}, send, ({SESSION_READER})(), controller.signal)
                .finally(() => runs.delete({nonce}));
            }}"#,
            include_str!("anchanto.js")
        );
        let tab_id = job.tab.clone();
        let view = job.view.as_ref();
        let source = view.or_else(|| {
            tab_id
                .as_deref()
                .and_then(|tab| self.tab(tab))
                .map(|tab| &tab.view)
        });
        if source.is_none_or(|view| view.evaluate_script(&script).is_err()) {
            self.mass_stop(profile, "Could not start the report session.");
        }
    }

    pub fn mass_event(&mut self, event: Event) {
        match event {
            Event::Probe {
                profile,
                tab,
                signed_in,
            } => {
                if self.mass_tab(&profile).is_none_or(|view| view.id != tab) {
                    return;
                }
                let signed_in = signed_in && !self.mass.status.get(&profile).is_some_and(|status| status.paused);
                let value = (tab, signed_in);
                if self.mass.ready.get(&profile) == Some(&value) {
                    return;
                }
                self.mass.ready.insert(profile, value);
            }
            Event::Loaded { profile, run, url } => {
                let Some(job) = self
                    .mass
                    .jobs
                    .get_mut(&profile)
                    .filter(|job| job.run == run)
                else {
                    return;
                };
                if !job.site.matches(&url) {
                    return;
                }
                if job.script_started {
                    if job.end.is_none() {
                        self.mass_stop(&profile, "The OMS session reloaded. Open the profile and start the report again.");
                    }
                } else {
                    self.mass_launch_script(&profile);
                }
            }
            Event::Script {
                profile,
                run,
                origin,
                body,
            } => {
                if self.locked || body.len() > 1_500_000 {
                    return;
                }
                let Some(job) =
                    self.mass.jobs.get_mut(&profile).filter(|job| {
                        job.run == run && job.site.matches(&origin) && job.end.is_none()
                    })
                else {
                    return;
                };
                let Ok(packet) = serde_json::from_str::<Packet>(&body) else {
                    return;
                };
                if packet.run != run {
                    return;
                }
                let status = self.mass.status.entry(profile.clone()).or_default();
                match packet.event {
                    Message::Task { key, status: text } if TASKS.contains(&key.as_str()) => {
                        status.tasks.insert(key, text.chars().take(100).collect());
                        status.message = "Processing reports".into();
                    }
                    Message::Options { stores, warehouses } if job.mode == Mode::Lookup => {
                        status.stores = stores;
                        status.warehouses = warehouses;
                    }
                    Message::File { key, url, name }
                        if job.mode == Mode::Export
                            && TASKS.contains(&key.as_str())
                            && job.file_keys.insert(key.clone()) =>
                    {
                        match job
                            .site
                            .file(&url)
                            .and_then(|url| report_name(&url, &name).map(|name| (url, name)))
                        {
                            Ok((url, name)) => {
                                job.pending_files += 1;
                                let file = uuid::Uuid::new_v4().to_string();
                                self.download_items.push(download::Record {
                                    id: file.clone(),
                                    name: name.clone(),
                                    path: None,
                                    received: 0,
                                    total: None,
                                    status: "waiting".into(),
                                });
                                let transfer = Transfer {
                                    profile,
                                    run,
                                    key,
                                    file,
                                    url,
                                    name,
                                    cancelled: job.cancelled.clone(),
                                    settings: self.settings.downloads.clone(),
                                    sender: self.mass.sender.clone(),
                                };
                                std::thread::spawn(move || transfer.run());
                            }
                            Err(error) => {
                                job.failed += 1;
                                status.tasks.insert(key, error);
                            }
                        }
                    }
                    Message::End(end) => {
                        job.end = Some(end);
                        job.view = None;
                        job.tab = None;
                        self.visibility();
                        self.mass_finish(&profile);
                    }
                    _ => {}
                }
            }
            Event::FileProgress {
                file,
                received,
                total,
                status,
            } => {
                self.update_download(&file, received, total, status, false);
                return;
            }
            Event::FilePath { file, path } => {
                if let Some(item) = self.download_items.iter_mut().find(|item| item.id == file) {
                    item.name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into();
                    item.path = Some(path);
                    item.status = "downloading".into();
                }
            }
            Event::FileDone {
                profile,
                run,
                key,
                file,
                result,
            } => {
                if let Some(item) = self.download_items.iter_mut().find(|item| item.id == file) {
                    if result.as_ref().is_ok_and(Option::is_none) {
                        item.status = "canceled".into();
                    }
                }
                if let Some(job) = self
                    .mass
                    .jobs
                    .get_mut(&profile)
                    .filter(|job| job.run == run)
                {
                    job.pending_files = job.pending_files.saturating_sub(1);
                    let status = self.mass.status.entry(profile.clone()).or_default();
                    let text = match result {
                        Ok(Some(_)) => {
                            job.saved += 1;
                            "Saved".into()
                        }
                        Ok(None) => {
                            job.cancelled_files += 1;
                            "Save canceled".into()
                        }
                        Err(error) => {
                            job.failed += 1;
                            error
                        }
                    };
                    status.tasks.insert(key, text);
                    self.mass_finish(&profile);
                }
            }
        }
        self.send_state();
    }

    fn mass_finish(&mut self, profile: &str) {
        if self
            .mass
            .jobs
            .get(profile)
            .is_none_or(|job| job.end.is_none() || job.pending_files > 0)
        {
            return;
        }
        let job = self.mass.jobs.remove(profile).unwrap();
        let end = job.end.unwrap();
        let tab = self.mass_tab(profile).map(|tab| tab.id.clone());
        let status = self.mass.status.entry(profile.into()).or_default();
        status.paused = matches!(end.error.as_deref(), Some("tab_session" | "unauthorized"));
        if status.paused {
            status.stores.clear();
            status.warehouses.clear();
        }
        if let Some(tab) = tab {
            if status.paused || (job.mode == Mode::Lookup && end.error.is_none()) {
                self.mass.ready.insert(profile.into(), (tab, !status.paused));
            }
        }
        status.message = match end.error.as_deref() {
            Some("tab_session") => "The OMS tab has no report sign-in data. Open the signed-in dashboard and try the lookup again.".into(),
            Some("unauthorized") => "Anchanto rejected this profile’s report session. Open the OMS dashboard, refresh it, and try the lookup again.".into(),
            Some("permission") => "Anchanto denied access to the reports.".into(),
            Some("connection") => "Could not reach the Anchanto reports service.".into(),
            Some(_) => "Anchanto returned an unexpected report response.".into(),
            None if job.mode == Mode::Lookup => "Signed in · Store and warehouse names refreshed.".into(),
            None => format!(
                "{} saved · {} skipped · {} failed · {} canceled",
                job.saved,
                end.skipped,
                job.failed + end.failed,
                job.cancelled_files
            ),
        };
        if job.mode == Mode::Export && !self.locked {
            let profile_name = self
                .settings
                .accounts
                .iter()
                .find(|account| account.id == profile)
                .map(|account| account.name.as_str())
                .unwrap_or("Anchanto OMS");
            let message = format!("{profile_name}\n{}", status.message);
            self.notification.show(
                &self.window,
                &message,
                end.error.is_none() && job.failed + end.failed == 0,
                &self.settings.theme,
            );
        }
        // Schedule the next interval from completion so long reports never queue back-to-back.
        if job.mode == Mode::Export {
            self.mass_reset_timer(profile);
        }
    }
}

fn report_name(url: &Url, suggestion: &str) -> Result<String, String> {
    let basename = if suggestion.is_empty() {
        let component = url
            .path_segments()
            .and_then(|mut parts| parts.next_back())
            .unwrap_or("");
        decode_percent(component)
    } else {
        suggestion.to_string()
    };
    let name = download::filename(&basename);
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".xls") || lower.ends_with(".xlsx") {
        Ok(name)
    } else {
        Err("Anchanto did not supply an Excel report filename.".into())
    }
}

fn decode_percent(text: &str) -> String {
    let mut decoded = Vec::new();
    let mut input = text.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let high = input.next().and_then(|ch| char::from(ch).to_digit(16));
            let low = input.next().and_then(|ch| char::from(ch).to_digit(16));
            if let (Some(h), Some(l)) = (high, low) {
                decoded.push((h * 16 + l) as u8);
                continue;
            }
            return text.to_string();
        }
        decoded.push(byte);
    }
    String::from_utf8(decoded).unwrap_or_else(|_| text.to_string())
}

struct Transfer {
    profile: String,
    run: String,
    key: String,
    file: String,
    url: Url,
    name: String,
    settings: crate::model::DownloadSettings,
    cancelled: Arc<AtomicBool>,
    sender: mpsc::Sender<Event>,
}

impl Transfer {
    fn progress(&self, received: u64, total: Option<u64>, status: &str) {
        let _ = self.sender.send(Event::FileProgress {
            file: self.file.clone(),
            received,
            total,
            status: status.into(),
        });
    }

    fn run(self) {
        let result = self.save();
        match &result {
            Ok(Some(bytes)) => self.progress(*bytes, Some(*bytes), "complete"),
            Ok(None) => self.progress(0, None, "canceled"),
            Err(_) => self.progress(0, None, "interrupted"),
        }
        let _ = self.sender.send(Event::FileDone {
            profile: self.profile,
            run: self.run,
            key: self.key,
            file: self.file,
            result,
        });
    }

    fn save(&self) -> Result<Option<u64>, String> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let target = if self.settings.needs_prompt(&self.name) {
            let _guard = SAVE_PROMPT.lock().map_err(|_| "Save As is unavailable.")?;
            if self.cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            download::choose_target(&self.settings, &self.name)?
        } else {
            download::choose_target(&self.settings, &self.name)?
        };
        let Some(target) = target else {
            return Ok(None);
        };
        let _ = self.sender.send(Event::FilePath {
            file: self.file.clone(),
            path: target.path.clone(),
        });
        let result = report_file::save(
            &self.url,
            &target.path,
            &self.cancelled,
            |received, total| self.progress(received, total, "downloading"),
        );
        if result.is_err() && target.reserved {
            let _ = std::fs::remove_file(&target.path);
        }
        if self.cancelled.load(Ordering::Relaxed) && result.is_err() {
            return Ok(None);
        }
        result.map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tenant_storage_can_supply_a_report() {
        let site = Site {
            origin: OMS_ORIGIN.into(),
            api: OMS_API.into(),
            test: false,
        };
        let good = "https://s3-ap-southeast-1.amazonaws.com/lorealoms-production/production/report_attachment_reports/1/original/Stock%20List.xls";
        let url = site.file(good).unwrap();
        assert_eq!(report_name(&url, "").unwrap(), "Stock List.xls");
        assert_eq!(
            report_name(&url, "Exact FILE.xlsx").unwrap(),
            "Exact FILE.xlsx"
        );
        for bad in [
            good.replace("https://", "http://"),
            good.replace("amazonaws.com", "amazonaws.com.invalid"),
            good.replace("lorealoms-production", "another-tenant"),
            good.replace("s3-ap", "user:password@s3-ap"),
        ] {
            assert!(site.file(&bad).is_err());
        }
        assert!(report_name(&url, "unexpected.exe").is_err());
    }
}
