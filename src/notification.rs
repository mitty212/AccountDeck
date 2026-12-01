use crate::AppEvent;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event_loop::EventLoopProxy,
    window::Window,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
};
use wry::{Rect, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};
pub struct Notification {
    pub view: WebView,
    deadline: Cell<Option<Instant>>,
    size: Cell<(u32, u32, u64)>,
}
impl Notification {
    pub fn new(
        window: &Window,
        shell: &WebView,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<Self, String> {
        let view = WebViewBuilder::new()
            .with_environment(shell.environment())
            .with_custom_protocol("decknotice".into(), |_, _| {
                wry::http::Response::builder()
                    .header("Content-Type", "text/html; charset=utf-8")
                    .body(std::borrow::Cow::Borrowed(
                        include_bytes!("notification.html").as_slice(),
                    ))
                    .unwrap()
            })
            .with_url("decknotice://localhost/notice.html")
            .with_bounds(Self::bounds(window))
            .with_visible(false)
            .with_focused(false)
            .with_navigation_handler(|url| {
                url == "http://decknotice.localhost/notice.html" || url == "about:blank"
            })
            .with_ipc_handler(move |request| {
                if request.uri().host() == Some("decknotice.localhost")
                    && request.uri().path() == "/notice.html"
                {
                    let _ = proxy.send_event(AppEvent::Notification(request.body().clone()));
                }
            })
            .build_as_child(window)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            view,
            deadline: Cell::new(None),
            size: Cell::new((0, 0, 0)),
        })
    }
    fn bounds(window: &Window) -> Rect {
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        Rect {
            position: LogicalPosition::new(
                (size.width - 396.).max(8.),
                (size.height - 156.).max(8.),
            )
            .into(),
            size: LogicalSize::new(380., 140.).into(),
        }
    }
    pub fn show(&self, window: &Window, message: &str, success: bool, theme: &str) {
        let args = serde_json::json!({"message":message,"success":success,"theme":theme});
        let _ = self
            .view
            .evaluate_script(&format!("window.showNotification({args})"));
        self.deadline
            .set(Some(Instant::now() + Duration::from_secs(8)));
        self.resize(window);
        let _ = self.view.set_visible(true);
        self.raise();
    }
    fn raise(&self) {
        unsafe {
            let _ = SetWindowPos(
                self.view.hwnd(),
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }
    fn resize(&self, window: &Window) {
        let size = window.inner_size();
        let key = (size.width, size.height, window.scale_factor().to_bits());
        if self.size.replace(key) != key {
            let _ = self.view.set_bounds(Self::bounds(window));
        }
    }
    pub fn hide(&self) {
        self.deadline.set(None);
        let _ = self.view.set_visible(false);
    }
    pub fn tick(&self, window: &Window, blocked: bool) {
        if let Some(deadline) = self.deadline.get() {
            if blocked || Instant::now() >= deadline {
                self.hide()
            } else {
                self.resize(window);
                self.raise();
            }
        }
    }
}
