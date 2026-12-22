use std::{
    ffi::c_void,
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use url::Url;
use windows::{
    Win32::Networking::WinHttp::*,
    core::{HSTRING, PCWSTR, w},
};

struct Handle(*mut c_void);

impl Handle {
    fn open(handle: *mut c_void) -> Result<Self, String> {
        if handle.is_null() {
            Err("Could not open the report transfer.".into())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// The caller checks the tenant's storage allowlist. This transfer uses a separate WinHTTP
/// session without the profile's cookies, token, automatic authentication or redirects.
pub fn save(
    url: &Url,
    path: &Path,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<u64, String> {
    let session = Handle::open(unsafe {
        WinHttpOpen(
            w!("AccountDeck"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    })?;
    let host = HSTRING::from(url.host_str().ok_or("Invalid report host.")?);
    let connection = Handle::open(unsafe {
        WinHttpConnect(
            session.0,
            &host,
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
    unsafe {
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&disabled.to_ne_bytes()),
        )
        .and_then(|_| WinHttpSetTimeouts(request.0, 15000, 15000, 15000, 30000))
        .and_then(|_| WinHttpSendRequest(request.0, None, None, 0, 0, 0))
        .and_then(|_| WinHttpReceiveResponse(request.0, ptr::null_mut()))
        .map_err(|_| "Could not fetch the report file from storage.")?;
    }
    let number_header = |flag| -> Option<u32> {
        let mut value = 0u32;
        let mut len = 4;
        let mut index = 0;
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                flag | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut value as *mut u32).cast()),
                &mut len,
                &mut index,
            )
        }
        .ok()?;
        Some(value)
    };
    if number_header(WINHTTP_QUERY_STATUS_CODE) != Some(200) {
        return Err("Report storage refused the file download.".into());
    }
    let total = number_header(WINHTTP_QUERY_CONTENT_LENGTH).map(u64::from);
    let temporary = path.with_file_name(format!(".accountdeck-{}.part", uuid::Uuid::new_v4()));
    let started = Instant::now();
    let result = (|| {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|e| format!("Could not create the report file: {e}"))?;
        let mut received = 0u64;
        let mut buffer = [0u8; 65536];
        let mut last_progress = Instant::now();
        progress(0, total);
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Err("Stopped.".into());
            }
            if started.elapsed() >= Duration::from_secs(600) {
                return Err("The report file transfer timed out.".into());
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
            .map_err(|_| "The report file transfer was interrupted.")?;
            if size == 0 {
                break;
            }
            file.write_all(&buffer[..size as usize])
                .map_err(|e| format!("Could not write the report: {e}"))?;
            received += u64::from(size);
            if last_progress.elapsed() >= Duration::from_millis(150) {
                progress(received, total);
                last_progress = Instant::now();
            }
        }
        if received == 0 || total.is_some_and(|length| received != length) {
            return Err("Storage returned an incomplete report file.".into());
        }
        file.sync_all()
            .map_err(|e| format!("Could not flush the report: {e}"))?;
        drop(file);
        if cancelled.load(Ordering::Relaxed) {
            return Err("Stopped.".into());
        }
        fs::rename(&temporary, path).map_err(|e| format!("Could not save the report: {e}"))?;
        Ok(received)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
