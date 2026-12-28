use crate::{
    App, download, lazada_http,
    model::DownloadSettings,
    session::{self, SavedCookie},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use url::Url;

pub const REPORTS: &[&str] = &[
    "01_fulfilment_sku",
    "02_platform_product",
    "03_multi_stock_allocation",
    "04_realtime_inventory",
    "05_inventory_aging",
];
const MAX_PROFILES: usize = 3;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub reports: Vec<String>,
    pub warehouse_code: String,
    pub interval_minutes: u32,
    pub keepalive_minutes: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            reports: REPORTS.iter().map(|key| (*key).into()).collect(),
            warehouse_code: "OMS-LAZADA-VN-W-1".into(),
            interval_minutes: 0,
            keepalive_minutes: 15,
        }
    }
}

impl Config {
    pub fn validate(&mut self) -> Result<(), String> {
        self.warehouse_code = self.warehouse_code.trim().into();
        if self.reports.is_empty()
            || self.reports.len() > REPORTS.len()
            || self
                .reports
                .iter()
                .any(|key| !REPORTS.contains(&key.as_str()))
        {
            return Err("Select at least one Lazada report.".into());
        }
        self.reports.sort();
        self.reports.dedup();
        if self.warehouse_code.len() > 160
            || self.warehouse_code.chars().any(char::is_control)
            || (self.warehouse_code.is_empty()
                && self.reports.iter().any(|key| {
                    matches!(
                        key.as_str(),
                        "03_multi_stock_allocation" | "04_realtime_inventory"
                    )
                }))
        {
            return Err(
                "Choose a warehouse for allocation and real-time inventory reports.".into(),
            );
        }
        if self.interval_minutes > 10080 || self.keepalive_minutes > 1440 {
            return Err("Use a report interval up to 10,080 minutes and a session interval up to 1,440 minutes.".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Site {
    origin: String,
    aic: String,
    bms: String,
    icp: String,
    test: bool,
}

impl Default for Site {
    fn default() -> Self {
        #[cfg(debug_assertions)]
        if crate::browser::qa_port(None).is_some() {
            let local = |key| {
                std::env::var(key)
                    .ok()
                    .and_then(|value| Url::parse(&value).ok())
                    .filter(|url| url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))
                    .map(|url| url.origin().ascii_serialization())
            };
            if let (Some(origin), Some(aic), Some(bms), Some(icp)) = (
                local("ACCOUNTDECK_QA_LAZADA_ORIGIN"),
                local("ACCOUNTDECK_QA_LAZADA_AIC"),
                local("ACCOUNTDECK_QA_LAZADA_BMS"),
                local("ACCOUNTDECK_QA_LAZADA_ICP"),
            ) {
                return Self {
                    origin,
                    aic,
                    bms,
                    icp,
                    test: true,
                };
            }
        }
        Self {
            origin: "https://bms.lazada.com".into(),
            aic: "https://aic-sg.ascp.alibaba.com".into(),
            bms: "https://bms-sg.ascp.alibaba.com".into(),
            icp: "https://icp-sg.ascp.alibaba.com".into(),
            test: false,
        }
    }
}

impl Site {
    fn matches(&self, raw: &str) -> bool {
        Url::parse(raw).is_ok_and(|url| {
            let origin = url.origin().ascii_serialization();
            origin == self.origin
                || (!self.test && origin == "https://sellercenter.lazada.vn")
                || [self.aic.as_str(), self.bms.as_str(), self.icp.as_str()]
                    .contains(&origin.as_str())
        })
    }

    fn hosts(&self) -> Vec<String> {
        [&self.aic, &self.bms, &self.icp]
            .iter()
            .filter_map(|raw| Url::parse(raw).ok()?.host_str().map(str::to_owned))
            .collect()
    }
}

#[derive(Default, Serialize)]
struct Status {
    message: String,
    tasks: BTreeMap<String, String>,
    warehouses: Vec<Warehouse>,
    paused: bool,
}

#[derive(Serialize, Clone)]
pub struct Warehouse {
    code: String,
    name: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Export,
    Lookup,
    KeepAlive,
}

struct Active {
    run: String,
    mode: Mode,
    cancelled: Arc<AtomicBool>,
    files: HashSet<String>,
    started: Instant,
}

#[derive(Default)]
pub struct Summary {
    saved: usize,
    failed: usize,
    canceled: usize,
}

pub struct Failure {
    message: String,
    expired: bool,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            expired: false,
        }
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

pub enum Update {
    Task {
        key: String,
        status: String,
    },
    Warehouses(Vec<Warehouse>),
    Cookies(Vec<SavedCookie>),
    File(download::Record),
    Progress {
        file: String,
        received: u64,
        total: Option<u64>,
        status: String,
    },
}

pub enum Event {
    Probe {
        profile: String,
        signed_in: bool,
    },
    Prepared {
        profile: String,
        run: String,
        cookies: Result<Vec<SavedCookie>, String>,
    },
    Update {
        profile: String,
        run: String,
        update: Update,
    },
    Done {
        profile: String,
        run: String,
        result: Result<Summary, Failure>,
    },
}

pub struct Manager {
    site: Site,
    jobs: HashMap<String, Active>,
    queue: VecDeque<(String, Mode)>,
    status: HashMap<String, Status>,
    ready: HashMap<String, bool>,
    suspended: HashSet<String>,
    next: HashMap<String, Instant>,
    keepalive: HashMap<String, Instant>,
    last_probe: Option<Instant>,
    sender: mpsc::Sender<Event>,
    receiver: mpsc::Receiver<Event>,
}

impl Default for Manager {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            site: Site::default(),
            jobs: HashMap::new(),
            queue: VecDeque::new(),
            status: HashMap::new(),
            ready: HashMap::new(),
            suspended: HashSet::new(),
            next: HashMap::new(),
            keepalive: HashMap::new(),
            last_probe: None,
            sender,
            receiver,
        }
    }
}

impl App {
    fn lazada_supported(&self, id: &str) -> bool {
        self.settings.accounts.iter().any(|account| {
            account.id == id
                && (self.lazada.site.matches(&account.url)
                    || self.settings.lazada_download.contains_key(id)
                    || self.browsers.get(id).is_some_and(|browser| {
                        browser
                            .tabs
                            .iter()
                            .any(|tab| self.lazada.site.matches(&tab.url))
                    })
                    || self.settings.open_tabs.get(id).is_some_and(|tabs| {
                        tabs.iter().any(|tab| self.lazada.site.matches(&tab.url))
                    }))
        })
    }

    pub fn lazada_state(&self) -> Vec<Value> {
        self.settings.accounts.iter().filter(|account| self.lazada_supported(&account.id)).map(|account| {
            let id = &account.id;
            json!({
                "id": id, "name": account.name, "provider": "lazada",
                "config": self.settings.lazada_download.get(id).cloned().unwrap_or_default(),
                "signed_in": self.lazada.ready.get(id), "status": self.lazada.status.get(id),
                "running": self.lazada.jobs.contains_key(id), "queued": self.lazada.queue.iter().any(|(key, _)| key == id),
                "refreshing": self.lazada.jobs.get(id).is_some_and(|job| job.mode == Mode::Lookup)
                    || self.lazada.queue.iter().any(|(key, mode)| key == id && *mode == Mode::Lookup),
                "sleeping": self.lazada.suspended.contains(id),
            })
        }).collect()
    }

    pub fn lazada_command(&mut self, op: &str, value: &Value) -> Result<(), String> {
        if op == "mass_run_selected" {
            let ids = value["ids"]
                .as_array()
                .ok_or("Select Lazada BMS profiles.")?;
            let profiles: HashSet<_> = ids.iter().filter_map(Value::as_str).collect();
            if profiles.is_empty()
                || profiles.len() != ids.len()
                || profiles.iter().any(|id| !self.lazada_supported(id))
            {
                return Err("Select one or more Lazada BMS profiles from the list.".into());
            }
            // A shared report selection applies to every checked account. Its warehouse stays profile-specific.
            let reports: Option<Vec<String>> = value
                .get("reports")
                .map(|reports| serde_json::from_value(reports.clone()))
                .transpose()
                .map_err(|_| "Invalid Lazada report selection.")?;
            let mut updated = Vec::new();
            for id in ids.iter().filter_map(Value::as_str) {
                let mut config: Config =
                    if value["id"].as_str() == Some(id) && !value["config"].is_null() {
                        serde_json::from_value(value["config"].clone())
                            .map_err(|_| "Invalid Lazada report settings.")?
                    } else {
                        self.settings
                            .lazada_download
                            .get(id)
                            .cloned()
                            .unwrap_or_default()
                    };
                if let Some(reports) = &reports {
                    config.reports = reports.clone();
                }
                config.validate()?;
                updated.push((id.to_string(), config));
            }
            for (id, config) in updated {
                self.settings.lazada_download.insert(id, config);
            }
            self.save()?;
            for id in ids.iter().filter_map(Value::as_str) {
                self.lazada_enqueue(id, Mode::Export);
            }
            return Ok(());
        }
        let id = value["id"].as_str().unwrap_or_default();
        if !self.lazada_supported(id) {
            return Err("Open Lazada BMS in this profile first.".into());
        }
        if op == "mass_stop" {
            self.lazada_stop(
                id,
                "Stopped. Requested Lazada exports may finish on the website.",
            );
            return Ok(());
        }
        if matches!(op, "mass_save" | "mass_run") {
            let mut config: Config = if value["config"].is_null() {
                self.settings
                    .lazada_download
                    .get(id)
                    .cloned()
                    .unwrap_or_default()
            } else {
                serde_json::from_value(value["config"].clone())
                    .map_err(|_| "Invalid Lazada report settings.")?
            };
            config.validate()?;
            self.settings.lazada_download.insert(id.into(), config);
            self.lazada_reset_timers(id);
            self.save()?;
        }
        match op {
            "mass_save" => {
                self.lazada.status.entry(id.into()).or_default().message =
                    "Lazada report settings saved.".into()
            }
            "mass_run" => self.lazada_enqueue(id, Mode::Export),
            "mass_lookup" => self.lazada_enqueue(id, Mode::Lookup),
            _ => return Err("Unknown Lazada report command.".into()),
        }
        Ok(())
    }

    fn lazada_reset_timers(&mut self, id: &str) {
        let config = self
            .settings
            .lazada_download
            .get(id)
            .cloned()
            .unwrap_or_default();
        for (timers, minutes) in [
            (&mut self.lazada.next, config.interval_minutes),
            (&mut self.lazada.keepalive, config.keepalive_minutes),
        ] {
            timers.remove(id);
            if minutes > 0 {
                timers.insert(
                    id.into(),
                    Instant::now() + Duration::from_secs(u64::from(minutes) * 60),
                );
            }
        }
    }

    fn lazada_enqueue(&mut self, id: &str, mode: Mode) {
        if self.lazada.suspended.contains(id)
            || self.lazada.jobs.contains_key(id)
            || self.lazada.queue.iter().any(|(key, _)| key == id)
        {
            return;
        }
        self.lazada.status.entry(id.into()).or_default().message = "Queued".into();
        self.lazada.queue.push_back((id.into(), mode));
    }

    fn lazada_stop(&mut self, id: &str, message: &str) {
        if let Some(job) = self.lazada.jobs.get(id) {
            job.cancelled.store(true, Ordering::Relaxed);
            for file in &mut self.download_items {
                if job.files.contains(&file.id)
                    && !matches!(
                        file.status.as_str(),
                        "complete" | "interrupted" | "canceled"
                    )
                {
                    file.status = "canceled".into();
                }
            }
        }
        self.lazada.queue.retain(|(key, _)| key != id);
        if self.lazada_supported(id) {
            self.lazada.status.entry(id.into()).or_default().message = message.into();
            self.lazada_reset_timers(id);
        }
    }

    pub fn lazada_pause(&mut self, id: &str) {
        self.lazada.suspended.insert(id.into());
        self.lazada_stop(id, "Paused while this profile is asleep.");
    }

    pub fn lazada_wake(&mut self, id: &str) {
        if self.lazada.suspended.remove(id) {
            self.lazada_reset_timers(id);
        }
    }

    pub fn lazada_forget(&mut self, id: &str) {
        self.lazada_stop(id, "Profile removed.");
        self.lazada.jobs.remove(id);
        self.settings.lazada_download.remove(id);
        self.lazada.status.remove(id);
        self.lazada.ready.remove(id);
        self.lazada.next.remove(id);
        self.lazada.keepalive.remove(id);
        self.lazada.suspended.remove(id);
    }

    pub fn lazada_stop_all(&mut self) {
        let ids: Vec<_> = self
            .lazada
            .jobs
            .keys()
            .chain(self.lazada.queue.iter().map(|(id, _)| id))
            .cloned()
            .collect();
        for id in ids {
            self.lazada_stop(&id, "Stopped.");
        }
    }

    pub fn lazada_tick(&mut self) {
        while let Ok(event) = self.lazada.receiver.try_recv() {
            self.lazada_event(event);
        }
        if self.locked || self.closing {
            return;
        }
        let now = Instant::now();
        if self
            .lazada
            .last_probe
            .is_none_or(|at| now.duration_since(at) >= Duration::from_secs(15))
        {
            self.lazada.last_probe = Some(now);
            for (id, browser) in &self.browsers {
                if !self.lazada_supported(id) || self.lazada.jobs.contains_key(id) {
                    continue;
                }
                let (sender, profile, url) = (
                    self.lazada.sender.clone(),
                    id.clone(),
                    Url::parse(&self.lazada.site.bms).unwrap(),
                );
                let _ = session::collect_cookies(
                    &browser.active().view,
                    self.lazada.site.hosts(),
                    move |cookies| {
                        let signed_in =
                            cookies.is_ok_and(|cookies| lazada_http::has_session(&cookies, &url));
                        let _ = sender.send(Event::Probe {
                            profile: profile.clone(),
                            signed_in,
                        });
                    },
                );
            }
        }
        let configs: Vec<_> = self
            .settings
            .lazada_download
            .iter()
            .map(|(id, config)| (id.clone(), config.clone()))
            .collect();
        let mut changed = false;
        for (id, config) in configs {
            if self.lazada.suspended.contains(&id)
                || self.lazada.jobs.contains_key(&id)
                || self.lazada.queue.iter().any(|(key, _)| key == &id)
                || self.lazada.status.get(&id).is_some_and(|s| s.paused)
            {
                continue;
            }
            for (mode, minutes) in [
                (Mode::Export, config.interval_minutes),
                (Mode::KeepAlive, config.keepalive_minutes),
            ] {
                if minutes == 0 {
                    continue;
                }
                let timers = if mode == Mode::Export {
                    &mut self.lazada.next
                } else {
                    &mut self.lazada.keepalive
                };
                let due = *timers
                    .entry(id.clone())
                    .or_insert(now + Duration::from_secs(u64::from(minutes) * 60));
                if due <= now {
                    self.lazada_enqueue(&id, mode);
                    changed = true;
                }
            }
        }
        let expired: Vec<_> = self
            .lazada
            .jobs
            .iter()
            .filter(|(_, job)| now.duration_since(job.started) > Duration::from_secs(45 * 60))
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.lazada_stop(&id, "Lazada Mass Download timed out.");
            changed = true;
        }
        while self.lazada.jobs.len() < MAX_PROFILES {
            let Some((id, mode)) = self.lazada.queue.pop_front() else {
                break;
            };
            if let Err(error) = self.lazada_start(&id, mode) {
                self.lazada.status.entry(id.clone()).or_default().message = error;
                self.lazada_reset_timers(&id);
            }
            changed = true;
        }
        if changed {
            self.send_state();
        }
    }

    fn lazada_start(&mut self, id: &str, mode: Mode) -> Result<(), String> {
        self.ensure_profile(id)?;
        let run = uuid::Uuid::new_v4().to_string();
        let (sender, profile, request) = (self.lazada.sender.clone(), id.to_string(), run.clone());
        session::collect_cookies(
            &self.browsers[id].active().view,
            self.lazada.site.hosts(),
            move |cookies| {
                let _ = sender.send(Event::Prepared {
                    profile: profile.clone(),
                    run: request.clone(),
                    cookies,
                });
            },
        )?;
        self.lazada.jobs.insert(
            id.into(),
            Active {
                run,
                mode,
                cancelled: Arc::new(AtomicBool::new(false)),
                files: HashSet::new(),
                started: Instant::now(),
            },
        );
        let status = self.lazada.status.entry(id.into()).or_default();
        if mode != Mode::KeepAlive {
            status.tasks.clear();
        }
        status.message = "Checking Lazada BMS and AIC sign-in".into();
        Ok(())
    }

    pub fn lazada_event(&mut self, event: Event) {
        match event {
            Event::Probe { profile, signed_in } => {
                let signed_in = signed_in
                    && !self
                        .lazada
                        .status
                        .get(&profile)
                        .is_some_and(|status| status.paused);
                if !self.browsers.contains_key(&profile)
                    || self.lazada.jobs.contains_key(&profile)
                    || self.lazada.ready.get(&profile) == Some(&signed_in)
                {
                    return;
                }
                self.lazada.ready.insert(profile, signed_in);
            }
            Event::Prepared {
                profile,
                run,
                cookies,
            } => {
                let Some(job) = self.lazada.jobs.get(&profile).filter(|job| job.run == run) else {
                    return;
                };
                if self.locked || self.closing || job.cancelled.load(Ordering::Relaxed) {
                    self.lazada_stop(&profile, "Stopped.");
                    self.lazada.jobs.remove(&profile);
                    self.send_state();
                    return;
                }
                let config = self
                    .settings
                    .lazada_download
                    .get(&profile)
                    .cloned()
                    .unwrap_or_default();
                let worker = Worker {
                    profile,
                    run,
                    mode: job.mode,
                    site: self.lazada.site.clone(),
                    cancelled: job.cancelled.clone(),
                    sender: self.lazada.sender.clone(),
                    config,
                    downloads: self.settings.downloads.clone(),
                };
                std::thread::spawn(move || {
                    let result = cookies
                        .map_err(Failure::from)
                        .and_then(|cookies| worker.execute(cookies));
                    let _ = worker.sender.send(Event::Done {
                        profile: worker.profile.clone(),
                        run: worker.run.clone(),
                        result,
                    });
                });
            }
            Event::Update {
                profile,
                run,
                update,
            } => {
                let Some(job) = self
                    .lazada
                    .jobs
                    .get_mut(&profile)
                    .filter(|job| job.run == run)
                else {
                    return;
                };
                if job.cancelled.load(Ordering::Relaxed) && !matches!(&update, Update::Cookies(_)) {
                    return;
                }
                match update {
                    Update::Task { key, status } => {
                        self.lazada
                            .status
                            .entry(profile)
                            .or_default()
                            .tasks
                            .insert(key, status);
                    }
                    Update::Warehouses(warehouses) => {
                        self.lazada.status.entry(profile).or_default().warehouses = warehouses;
                    }
                    Update::Cookies(cookies) => {
                        if let Some(browser) = self.browsers.get(&profile) {
                            if session::apply_cookies(&browser.active().view, &cookies).is_err() {
                                self.lazada_stop(&profile, "Could not refresh the browser’s Lazada session. Open BMS and run again.");
                            }
                        }
                    }
                    Update::File(record) => {
                        job.files.insert(record.id.clone());
                        if let Some(old) = self
                            .download_items
                            .iter_mut()
                            .find(|item| item.id == record.id)
                        {
                            *old = record;
                        } else {
                            self.download_items.push(record);
                        }
                    }
                    Update::Progress {
                        file,
                        received,
                        total,
                        status,
                    } => {
                        self.update_download(&file, received, total, status, false);
                        return;
                    }
                }
            }
            Event::Done {
                profile,
                run,
                result,
            } => {
                if self
                    .lazada
                    .jobs
                    .get(&profile)
                    .is_none_or(|job| job.run != run)
                {
                    return;
                }
                let job = self.lazada.jobs.remove(&profile).unwrap();
                let status = self.lazada.status.entry(profile.clone()).or_default();
                status.paused = result.as_ref().is_err_and(|error| error.expired);
                if status.paused {
                    status.warehouses.clear();
                }
                if status.paused || result.is_ok() {
                    self.lazada.ready.insert(profile.clone(), !status.paused);
                }
                let success = result.as_ref().is_ok_and(|summary| summary.failed == 0);
                status.message = match result {
                    Err(error) => error.message,
                    Ok(_) if job.mode == Mode::Lookup => {
                        "Signed in · BMS and AIC verified · Warehouse names refreshed.".into()
                    }
                    Ok(_) if job.mode == Mode::KeepAlive => {
                        "Lazada BMS and AIC sessions are active.".into()
                    }
                    Ok(summary) => format!(
                        "{} saved · {} failed · {} canceled",
                        summary.saved, summary.failed, summary.canceled
                    ),
                };
                let stopped = job.cancelled.load(Ordering::Relaxed);
                if stopped {
                    status.message = "Stopped.".into();
                }
                if job.mode == Mode::Export && !self.locked && !stopped {
                    let name = self
                        .settings
                        .accounts
                        .iter()
                        .find(|account| account.id == profile)
                        .map(|account| account.name.as_str())
                        .unwrap_or("Lazada BMS");
                    self.notification.show(
                        &self.window,
                        &format!("{name}\n{}", status.message),
                        success,
                        &self.settings.theme,
                    );
                }
                self.lazada_reset_timers(&profile);
            }
        }
        self.send_state();
    }
}

struct Worker {
    profile: String,
    run: String,
    mode: Mode,
    site: Site,
    config: Config,
    downloads: DownloadSettings,
    cancelled: Arc<AtomicBool>,
    sender: mpsc::Sender<Event>,
}

impl Worker {
    fn emit(&self, update: Update) {
        let _ = self.sender.send(Event::Update {
            profile: self.profile.clone(),
            run: self.run.clone(),
            update,
        });
    }

    fn task(&self, key: &str, status: &str) {
        self.emit(Update::Task {
            key: key.into(),
            status: status.into(),
        });
    }

    fn request(
        &self,
        client: &mut lazada_http::Client,
        url: &Url,
        timeout: u64,
        file: Option<(&str, &Path)>,
    ) -> Result<lazada_http::Response, Failure> {
        let response = client.get(
            url,
            Duration::from_secs(timeout),
            match file {
                Some((_, path)) => lazada_http::Output::Xlsx(path),
                None => lazada_http::Output::Json,
            },
            &self.cancelled,
            |received, total| {
                if let Some((file, _)) = file {
                    self.emit(Update::Progress {
                        file: file.into(),
                        received,
                        total,
                        status: "downloading".into(),
                    });
                }
            },
        );
        if !client.refreshed.is_empty() {
            self.emit(Update::Cookies(std::mem::take(&mut client.refreshed)));
        }
        let response = response.map_err(Failure::from)?;
        if response.status == 401 || (300..400).contains(&response.status) {
            return Err(Failure {
                message:
                    "Lazada session expired. Open this profile, sign in to BMS, and run again."
                        .into(),
                expired: true,
            });
        }
        if response.status != 200 {
            return Err(format!("Lazada report request failed (HTTP {}).", response.status).into());
        }
        Ok(response)
    }

    fn json(
        &self,
        client: &mut lazada_http::Client,
        url: &Url,
        timeout: u64,
        health: bool,
    ) -> Result<Value, Failure> {
        let response = self.request(client, url, timeout, None)?;
        let value: Value = serde_json::from_slice(&response.body).map_err(|_| Failure {
            message:
                "Lazada returned an unexpected response. Open BMS and check this profile’s sign-in."
                    .into(),
            expired: health,
        })?;
        if value["success"] != true {
            return Err(Failure { message: if health { "Lazada could not validate both report sessions. Open BMS in this profile, refresh it, and run again." } else { "Lazada rejected the report request." }.into(), expired: health });
        }
        Ok(value)
    }

    fn execute(&self, cookies: Vec<SavedCookie>) -> Result<Summary, Failure> {
        let bms_url = Url::parse(&self.site.bms).unwrap();
        if !lazada_http::has_session(&cookies, &bms_url) {
            return Err(Failure {
                message:
                    "This profile has no Lazada BMS session. Open BMS and sign in, then run again."
                        .into(),
                expired: true,
            });
        }
        let mut client = lazada_http::Client::new(
            self.site.origin.clone(),
            vec![
                self.site.aic.clone(),
                self.site.bms.clone(),
                self.site.icp.clone(),
            ],
            cookies,
        )
        .map_err(Failure::from)?;
        for (origin, path) in [
            (
                &self.site.bms,
                "/webapi/notification/message/getMessageCount",
            ),
            (
                &self.site.aic,
                "/lazada/fbl/fulfilmentProduct/queryFulfilmentStatistic",
            ),
        ] {
            self.json(
                &mut client,
                &Url::parse(&format!("{origin}{path}")).unwrap(),
                30,
                true,
            )?;
        }
        if self.mode == Mode::KeepAlive {
            return Ok(Summary::default());
        }
        if self.mode == Mode::Lookup {
            let value = self.json(
                &mut client,
                &Url::parse(&format!(
                    "{}/webapi/outboundOrder/queryWarehouseList?type=1",
                    self.site.icp
                ))
                .unwrap(),
                30,
                false,
            )?;
            let rows = value["data"]
                .as_array()
                .or_else(|| value["data"]["list"].as_array())
                .ok_or("Lazada returned no warehouse list.")?;
            let warehouses = rows
                .iter()
                .take(3000)
                .filter_map(|row| {
                    let code = row["warehouseCode"].as_str()?.trim();
                    if code.is_empty() || code.len() > 160 || code.chars().any(char::is_control) {
                        return None;
                    }
                    let name = ["warehouseAlias", "warehouseName"]
                        .iter()
                        .filter_map(|field| row[field].as_str())
                        .map(str::trim)
                        .find(|name| !name.is_empty())
                        .unwrap_or(code);
                    Some(Warehouse {
                        code: code.into(),
                        name: name.chars().take(160).collect(),
                    })
                })
                .collect();
            self.emit(Update::Warehouses(warehouses));
            return Ok(Summary::default());
        }
        let mut summary = Summary::default();
        for key in &self.config.reports {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err("Stopped.".into());
            }
            match self.export(&mut client, key) {
                Ok(true) => {
                    summary.saved += 1;
                    self.task(key, "Saved");
                }
                Ok(false) => {
                    summary.canceled += 1;
                    self.task(key, "Save canceled");
                }
                Err(error) => {
                    self.task(key, &error.message);
                    if error.expired || self.cancelled.load(Ordering::Relaxed) {
                        return Err(error);
                    }
                    summary.failed += 1;
                }
            }
        }
        Ok(summary)
    }

    fn export(&self, client: &mut lazada_http::Client, key: &str) -> Result<bool, Failure> {
        self.task(key, "Requesting export");
        let url = trigger_url(&self.site, &self.config, key)?;
        let triggered = self.json(client, &url, 60, false)?;
        let task = triggered["data"]
            .as_u64()
            .filter(|id| *id > 0)
            .ok_or("Lazada returned no export task ID.")?;
        let deadline = Instant::now()
            + if self.site.test {
                Duration::from_secs(2)
            } else {
                Duration::from_secs(420)
            };
        loop {
            self.wait(if self.site.test {
                Duration::from_millis(60)
            } else {
                Duration::from_secs(6)
            })?;
            if Instant::now() >= deadline {
                return Err("Timed out waiting for the Lazada export.".into());
            }
            let url = Url::parse(&format!(
                "{}/webapi/file/getTaskById?taskId={task}",
                self.site.bms
            ))
            .unwrap();
            let value = self.json(client, &url, 30, false)?;
            let data = &value["data"];
            if let Some(returned) = data["taskId"].as_u64() {
                if returned != task {
                    return Err("Lazada returned a different export task.".into());
                }
            }
            let status = data["status"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_uppercase();
            match status.as_str() {
                "SUCCESS" => {
                    return self.save(
                        client,
                        task,
                        data["exportFileName"].as_str().unwrap_or_default(),
                    );
                }
                "FAILED" | "FAIL" | "ERROR" => {
                    return Err("Lazada failed to compile this export.".into());
                }
                _ => {
                    let progress = data["progress"]
                        .as_f64()
                        .or_else(|| data["progress"].as_str()?.parse().ok());
                    let message = match progress
                        .filter(|percent| percent.is_finite() && (0.0..=100.0).contains(percent))
                    {
                        Some(percent) => format!("Compiling · {}%", percent.floor() as u32),
                        None => "Compiling".into(),
                    };
                    self.task(key, &message);
                }
            }
        }
    }

    fn wait(&self, duration: Duration) -> Result<(), Failure> {
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err("Stopped.".into());
            }
            std::thread::sleep(
                Duration::from_millis(50).min(deadline.saturating_duration_since(Instant::now())),
            );
        }
        Ok(())
    }

    fn save(
        &self,
        client: &mut lazada_http::Client,
        task: u64,
        original: &str,
    ) -> Result<bool, Failure> {
        let name = download::filename(original);
        if !name.to_ascii_lowercase().ends_with(".xlsx") {
            return Err("Lazada did not supply an XLSX report filename.".into());
        }
        let file = uuid::Uuid::new_v4().to_string();
        let mut record = download::Record {
            id: file.clone(),
            name: name.clone(),
            path: None,
            received: 0,
            total: None,
            status: "waiting".into(),
        };
        self.emit(Update::File(record.clone()));
        let result: Result<Option<u64>, Failure> = (|| {
            let target = {
                let _guard = crate::mass::SAVE_PROMPT
                    .lock()
                    .map_err(|_| "Save As is unavailable.")?;
                if self.cancelled.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                download::choose_target(&self.downloads, &name).map_err(Failure::from)?
            };
            let Some(target) = target else {
                return Ok(None);
            };
            record.path = Some(target.path.clone());
            record.status = "downloading".into();
            self.emit(Update::File(record.clone()));
            let temporary = target
                .path
                .with_file_name(format!(".accountdeck-{}.part", uuid::Uuid::new_v4()));
            let written: Result<u64, Failure> = (|| {
                if self.cancelled.load(Ordering::Relaxed) {
                    return Err("Stopped.".into());
                }
                let url = Url::parse(&format!(
                    "{}/webapi/file/getDownloadFile?taskId={task}",
                    self.site.bms
                ))
                .unwrap();
                let response = self.request(client, &url, 120, Some((&file, &temporary)))?;
                if self.cancelled.load(Ordering::Relaxed) {
                    return Err("Stopped.".into());
                }
                fs::rename(&temporary, &target.path)
                    .map_err(|_| "Could not save the report file.")?;
                Ok(response.received)
            })();
            if written.is_err() {
                let _ = fs::remove_file(&temporary);
                if target.reserved {
                    let _ = fs::remove_file(&target.path);
                }
            }
            written.map(Some)
        })();
        let (received, status) = match &result {
            Ok(Some(bytes)) => (*bytes, "complete"),
            Ok(None) => (0, "canceled"),
            Err(_) => (0, "interrupted"),
        };
        self.emit(Update::Progress {
            file,
            received,
            total: (received > 0).then_some(received),
            status: status.into(),
        });
        result.map(|saved| saved.is_some())
    }
}

fn trigger_url(site: &Site, config: &Config, key: &str) -> Result<Url, String> {
    let (origin, path, params) = match key {
        "01_fulfilment_sku" => (
            &site.aic,
            "/lazada/fbl/fulfilmentProduct/downloadFulfilmentProduct",
            vec![("total", "true")],
        ),
        "02_platform_product" => (
            &site.aic,
            "/lazada/fbl/platformProduct/downloadPlatformProduct",
            vec![("productStatus", "1")],
        ),
        "03_multi_stock_allocation" => (
            &site.bms,
            "/webapi/multichannel-inventory/exportChannelRule",
            vec![
                ("pageIndex", "1"),
                ("pageSize", "40"),
                ("storeCode", config.warehouse_code.as_str()),
            ],
        ),
        "04_realtime_inventory" => (
            &site.bms,
            "/webapi/inventory/getRealTimeInvExport",
            vec![
                ("code", "246"),
                ("realTimeInvQueryParam.pageIndex", "1"),
                ("realTimeInvQueryParam.pageSize", "20"),
                (
                    "realTimeInvQueryParam.warehouseCode",
                    config.warehouse_code.as_str(),
                ),
            ],
        ),
        "05_inventory_aging" => (
            &site.bms,
            "/webapi/oic-inventory-aging/exportOicInventoryAging",
            vec![
                ("code", "205"),
                ("queryParam.pageIndex", "1"),
                ("queryParam.pageSize", "20"),
            ],
        ),
        _ => return Err("Unsupported Lazada report.".into()),
    };
    let mut url = Url::parse(&format!("{origin}{path}")).map_err(|_| "Invalid Lazada endpoint.")?;
    url.query_pairs_mut().extend_pairs(params);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warehouse_codes_are_encoded_as_values_and_do_not_change_required_export_parameters() {
        let site = Site::default();
        let config = Config {
            warehouse_code: "WH & code=999".into(),
            ..Config::default()
        };
        let url = trigger_url(&site, &config, "04_realtime_inventory").unwrap();
        let params: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(params["code"], "246");
        assert_eq!(
            params["realTimeInvQueryParam.warehouseCode"],
            "WH & code=999"
        );
        assert_eq!(params.len(), 4);
        assert_eq!(
            trigger_url(&site, &config, "05_inventory_aging")
                .unwrap()
                .query_pairs()
                .find(|(key, _)| key == "code")
                .unwrap()
                .1,
            "205"
        );
        assert!(trigger_url(&site, &config, "unsupported").is_err());
    }

    #[test]
    fn settings_migrate_without_cookies_and_require_a_warehouse_only_for_filtered_reports() {
        let mut config: Config =
            serde_json::from_value(json!({"reports": ["01_fulfilment_sku"]})).unwrap();
        assert_eq!(config.keepalive_minutes, 15);
        config.warehouse_code.clear();
        config.validate().unwrap();
        config.reports.push("04_realtime_inventory".into());
        assert!(config.validate().is_err());
        config.warehouse_code = "OMS-LAZADA-VN-W-1".into();
        config.validate().unwrap();
        config.reports.push("unsupported".into());
        assert!(config.validate().is_err());
    }
}
