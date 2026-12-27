use crate::session::SavedCookie;
use std::{
    ffi::c_void,
    fs::OpenOptions,
    io::Write,
    path::Path,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use url::Url;
use windows::{
    Win32::Networking::WinHttp::*,
    core::{HSTRING, PCWSTR, w},
};

struct Handle(*mut c_void);

impl Handle {
    fn open(value: *mut c_void) -> Result<Self, String> {
        if value.is_null() {
            Err("Could not open the Lazada connection.".into())
        } else {
            Ok(Self(value))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    pub received: u64,
}

pub enum Output<'a> {
    Json,
    Xlsx(&'a Path),
}

pub struct Client {
    session: Handle,
    origin: String,
    allowed: Vec<String>,
    cookies: Vec<SavedCookie>,
    pub refreshed: Vec<SavedCookie>,
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

fn matches_cookie(cookie: &SavedCookie, url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let domain = cookie.domain.trim_start_matches('.');
    let domain_matches =
        host == domain || (cookie.domain.starts_with('.') && host.ends_with(&format!(".{domain}")));
    let path = url.path();
    let path_matches = path == cookie.path
        || (path.starts_with(&cookie.path)
            && (cookie.path.ends_with('/')
                || path.as_bytes().get(cookie.path.len()) == Some(&b'/')));
    domain_matches
        && path_matches
        && (!cookie.secure || url.scheme() == "https")
        && (cookie.session || cookie.expires > now())
        && cookie
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        && cookie
            .value
            .bytes()
            .all(|b| (0x20..0x7f).contains(&b) && b != b';')
}

pub fn has_session(cookies: &[SavedCookie], url: &Url) -> bool {
    cookies.iter().any(|cookie| {
        cookie.name == "SCMSESSID" && !cookie.value.is_empty() && matches_cookie(cookie, url)
    })
}

impl Client {
    pub fn new(
        origin: String,
        allowed: Vec<String>,
        cookies: Vec<SavedCookie>,
    ) -> Result<Self, String> {
        let session = Handle::open(unsafe {
            WinHttpOpen(
                w!(
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"
                ),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        })?;
        let cookies = cookies
            .into_iter()
            .filter(|cookie| {
                cookie.name != "JSESSIONID" && !cookie.value.eq_ignore_ascii_case("deleted")
            })
            .collect();
        Ok(Self {
            session,
            origin,
            allowed,
            cookies,
            refreshed: Vec::new(),
        })
    }

    pub fn get(
        &mut self,
        url: &Url,
        timeout: Duration,
        output: Output<'_>,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Result<Response, String> {
        if !self.allowed.contains(&url.origin().ascii_serialization()) {
            return Err("The report endpoint is outside the Lazada service.".into());
        }
        if cancelled.load(Ordering::Relaxed) {
            return Err("Stopped.".into());
        }
        let connection = Handle::open(unsafe {
            WinHttpConnect(
                self.session.0,
                &HSTRING::from(url.host_str().unwrap_or_default()),
                url.port_or_known_default().unwrap_or(443),
                0,
            )
        })?;
        let mut resource = url.path().to_string();
        if let Some(query) = url.query() {
            resource.push('?');
            resource.push_str(query);
        }
        let request = Handle::open(unsafe {
            WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                &HSTRING::from(resource),
                PCWSTR::null(),
                PCWSTR::null(),
                ptr::null(),
                if url.scheme() == "https" {
                    WINHTTP_FLAG_SECURE
                } else {
                    WINHTTP_OPEN_REQUEST_FLAGS(0)
                },
            )
        })?;
        let disabled =
            WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS;
        let timeout_ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        let cookie = self
            .cookies
            .iter()
            .filter(|cookie| matches_cookie(cookie, url))
            .map(|cookie| format!("{}={}", cookie.name, cookie.value))
            .collect::<Vec<_>>()
            .join("; ");
        let accept = match &output {
            Output::Json => "application/json",
            Output::Xlsx(_) => "*/*",
        };
        let headers: Vec<u16> = format!(
            "Cookie: {cookie}\r\nOrigin: {}\r\nReferer: {}/\r\nAccept: {accept}\r\n",
            self.origin, self.origin
        )
        .encode_utf16()
        .collect();
        let started = Instant::now();
        unsafe {
            WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&disabled.to_ne_bytes()),
            )
            .and_then(|_| WinHttpSetTimeouts(request.0, 15000, 15000, timeout_ms, timeout_ms))
            .and_then(|_| WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0))
            .and_then(|_| WinHttpReceiveResponse(request.0, ptr::null_mut()))
            .map_err(|_| "The Lazada request failed or timed out.")?;
        }
        let headers = response_headers(request.0)?;
        self.merge(url, &headers);
        let status = headers
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|value| value.parse::<u16>().ok())
            .ok_or("Lazada returned an invalid HTTP response.")?;
        // Never read a sign-in redirect or follow it to another origin.
        if status != 200 {
            return Ok(Response {
                status,
                body: Vec::new(),
                received: 0,
            });
        }
        let total = headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse::<u64>().ok());
        let mut destination = match output {
            Output::Json => None,
            Output::Xlsx(path) => Some(
                OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(path)
                    .map_err(|_| "Could not create the report file.")?,
            ),
        };
        const JSON_LIMIT: u64 = 4 * 1024 * 1024;
        if destination.is_none() && total.is_some_and(|size| size > JSON_LIMIT) {
            return Err("Lazada returned an oversized API response.".into());
        }
        let mut body = Vec::new();
        let mut received = 0;
        let mut buffer = [0u8; 65536];
        let mut last_progress = Instant::now();
        progress(0, total);
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Err("Stopped.".into());
            }
            if started.elapsed() >= timeout {
                return Err("The Lazada request timed out.".into());
            }
            let mut size = 0;
            unsafe {
                WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut size,
                )
            }
            .map_err(|_| "The Lazada transfer was interrupted.")?;
            if size == 0 {
                break;
            }
            received += u64::from(size);
            if let Some(file) = destination.as_mut() {
                let prefix = (4 - body.len()).min(size as usize);
                body.extend_from_slice(&buffer[..prefix]);
                if body.len() == 4 && body != b"PK\x03\x04" {
                    return Err("Lazada returned an error page instead of an XLSX report.".into());
                }
                file.write_all(&buffer[..size as usize])
                    .map_err(|_| "Could not write the report file.")?;
            } else {
                if received > JSON_LIMIT {
                    return Err("Lazada returned an oversized API response.".into());
                }
                body.extend_from_slice(&buffer[..size as usize]);
            }
            if last_progress.elapsed() >= Duration::from_millis(150) {
                progress(received, total);
                last_progress = Instant::now();
            }
        }
        if total.is_some_and(|size| size != received) {
            return Err("Lazada returned an incomplete report.".into());
        }
        if let Some(file) = destination {
            if body != b"PK\x03\x04" {
                return Err("Lazada returned an incomplete XLSX report.".into());
            }
            file.sync_all()
                .map_err(|_| "Could not flush the report file.")?;
        }
        progress(received, total);
        Ok(Response {
            status,
            body,
            received,
        })
    }

    fn merge(&mut self, url: &Url, headers: &str) {
        for (_, value) in headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .filter(|(key, _)| key.eq_ignore_ascii_case("set-cookie"))
        {
            let Ok(cookie) = cookie::Cookie::parse(value.trim().to_string()) else {
                continue;
            };
            if cookie.name() == "JSESSIONID"
                || cookie.value().is_empty()
                || cookie.value().eq_ignore_ascii_case("deleted")
            {
                continue;
            }
            let domain = cookie
                .domain()
                .map(|domain| format!(".{}", domain.trim_start_matches('.')))
                .unwrap_or_else(|| url.host_str().unwrap_or_default().into());
            let host = url.host_str().unwrap_or_default();
            if host != domain.trim_start_matches('.') && !host.ends_with(&domain) {
                continue;
            }
            let expires = cookie
                .max_age()
                .map(|duration| now() + duration.whole_seconds() as f64)
                .or_else(|| {
                    cookie
                        .expires_datetime()
                        .map(|date| date.unix_timestamp() as f64)
                });
            if expires.is_some_and(|expires| expires <= now()) {
                continue;
            }
            let saved = SavedCookie {
                name: cookie.name().into(),
                value: cookie.value().into(),
                domain,
                path: cookie.path().unwrap_or("/").into(),
                http_only: cookie.http_only().unwrap_or(false),
                secure: cookie.secure().unwrap_or(false),
                same_site: match cookie.same_site() {
                    Some(cookie::SameSite::None) => 0,
                    Some(cookie::SameSite::Strict) => 2,
                    _ => 1,
                },
                session: expires.is_none(),
                expires: expires.unwrap_or(-1.0),
            };
            if !matches_cookie(&saved, url) {
                continue;
            }
            self.cookies.retain(|previous| {
                !(previous.name == saved.name
                    && previous.domain == saved.domain
                    && previous.path == saved.path)
            });
            self.cookies.push(saved.clone());
            self.refreshed.push(saved);
        }
    }
}

fn response_headers(request: *mut c_void) -> Result<String, String> {
    let mut bytes = 0;
    let mut index = 0;
    unsafe {
        let _ = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_RAW_HEADERS_CRLF,
            PCWSTR::null(),
            None,
            &mut bytes,
            &mut index,
        );
    }
    if bytes == 0 || bytes > 1024 * 1024 {
        return Err("Lazada returned invalid response headers.".into());
    }
    let mut buffer = vec![0u16; bytes as usize / 2 + 1];
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_RAW_HEADERS_CRLF,
            PCWSTR::null(),
            Some(buffer.as_mut_ptr().cast()),
            &mut bytes,
            &mut index,
        )
    }
    .map_err(|_| "Could not read the Lazada response headers.")?;
    Ok(String::from_utf16_lossy(&buffer[..bytes as usize / 2])
        .trim_end_matches('\0')
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_cookie() -> SavedCookie {
        SavedCookie {
            name: "SCMSESSID".into(),
            value: "fixture-session".into(),
            domain: ".ascp.alibaba.com".into(),
            path: "/".into(),
            http_only: true,
            secure: true,
            same_site: 0,
            expires: -1.0,
            session: true,
        }
    }

    #[test]
    fn session_cookies_obey_domain_path_expiry_and_header_boundaries() {
        let url = Url::parse("https://bms-sg.ascp.alibaba.com/webapi/file/getTaskById").unwrap();
        let mut cookie = fixture_cookie();
        assert!(has_session(&[cookie.clone()], &url));
        assert!(!matches_cookie(
            &cookie,
            &Url::parse("https://bms-sg.ascp.alibaba.com.invalid/").unwrap()
        ));
        assert!(!matches_cookie(
            &cookie,
            &Url::parse("http://bms-sg.ascp.alibaba.com/").unwrap()
        ));
        cookie.path = "/webapi/other".into();
        assert!(!matches_cookie(&cookie, &url));
        cookie.path = "/webapi/file".into();
        assert!(matches_cookie(&cookie, &url));
        cookie.session = false;
        cookie.expires = 1.0;
        assert!(!matches_cookie(&cookie, &url));
        cookie.session = true;
        cookie.value = "fixture\r\nInjected: value".into();
        assert!(!matches_cookie(&cookie, &url));
    }

    #[test]
    fn server_rotation_preserves_httponly_session_and_ignores_deleted_and_stateless_values() {
        let url = Url::parse("https://bms-sg.ascp.alibaba.com/webapi/file/getTaskById").unwrap();
        let mut client = Client::new(
            "https://bms.lazada.com".into(),
            vec![url.origin().ascii_serialization()],
            vec![fixture_cookie()],
        )
        .unwrap();
        client.merge(&url, "HTTP/1.1 200 OK\r\nSet-Cookie: SCMSESSID=fixture-rotated; Domain=.ascp.alibaba.com; Path=/; HttpOnly; Secure; SameSite=None\r\nSet-Cookie: JSESSIONID=stateless; Path=/\r\nSet-Cookie: SCMSESSID=deleted; Domain=.ascp.alibaba.com; Path=/\r\nSet-Cookie: unrelated=fixture; Domain=example.com; Path=/\r\n");
        assert_eq!(client.cookies.len(), 1);
        assert_eq!(client.refreshed.len(), 1);
        assert_eq!(client.cookies[0].value, "fixture-rotated");
        assert!(
            client.cookies[0].http_only && client.cookies[0].secure && client.cookies[0].session
        );
    }
}
