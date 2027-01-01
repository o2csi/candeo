//! One HTTPS `GET`, with what the system provides (#541).
//!
//! WinHTTP on Windows, libsoup on Linux, which the web view already brings:
//! the system's proxy and the certificates it trusts, those a security suite
//! adds included, and no library of our own to keep up to date. Neither keeps
//! a cookie or a cache from one request to the next.
//!
//! It blocks: call it from a thread that may wait.

/// The name given. GitHub refuses a request without one; neither the version
/// nor the system is said.
const CLIENT: &str = "Candeo";

/// How long each step may take before giving up, in seconds.
const PATIENCE: u16 = 20;

/// The body at `address`, or why there is none. Any status but 200 is a failure.
pub(crate) fn get(address: &str, accept: &str) -> Result<Vec<u8>, String> {
    let (status, body) = system::get(address, accept)?;
    match status {
        200 => Ok(body),
        _ => Err(format!("answered {status}")),
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE,
    };

    /// A WinHTTP handle, closed when dropped.
    struct Handle(*mut c_void);

    impl Handle {
        fn new(raw: *mut c_void, doing: &str) -> Result<Self, String> {
            if raw.is_null() {
                Err(last(doing))
            } else {
                Ok(Self(raw))
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: a handle WinHTTP gave, closed once.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    fn last(doing: &str) -> String {
        format!("{doing}: {}", std::io::Error::last_os_error())
    }

    fn done(result: i32, doing: &str) -> Result<(), String> {
        if result == 0 {
            Err(last(doing))
        } else {
            Ok(())
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    pub(super) fn get(address: &str, accept: &str) -> Result<(u32, Vec<u8>), String> {
        let url = tauri::Url::parse(address).map_err(|e| e.to_string())?;
        let host = wide(url.host_str().ok_or("no host")?);
        let port = url.port_or_known_default().ok_or("no port")?;
        let path = match url.query() {
            Some(query) => wide(&format!("{}?{query}", url.path())),
            None => wide(url.path()),
        };
        let secure = if url.scheme() == "https" {
            WINHTTP_FLAG_SECURE
        } else {
            0
        };
        let client = wide(super::CLIENT);
        let verb = wide("GET");
        let headers = wide(&format!("Accept: {accept}"));
        let wait = i32::from(super::PATIENCE) * 1000;

        // Declared in the order they are made: each is closed before the one it
        // came from.
        //
        // SAFETY, here and below: every string is null-terminated and lives to
        // the end of this function, every handle is open, and every length is
        // the one of the buffer it goes with.
        let session = Handle::new(
            unsafe {
                WinHttpOpen(
                    client.as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    null(),
                    null(),
                    0,
                )
            },
            "no session",
        )?;
        done(
            unsafe { WinHttpSetTimeouts(session.0, wait, wait, wait, wait) },
            "no time limit",
        )?;
        let connection = Handle::new(
            unsafe { WinHttpConnect(session.0, host.as_ptr(), port, 0) },
            "no connection",
        )?;
        let request = Handle::new(
            unsafe {
                WinHttpOpenRequest(
                    connection.0,
                    verb.as_ptr(),
                    path.as_ptr(),
                    null(),
                    null(),
                    null(),
                    secure,
                )
            },
            "no request",
        )?;
        done(
            unsafe {
                // `u32::MAX`: as long as its terminator says.
                WinHttpSendRequest(request.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0)
            },
            "not sent",
        )?;
        done(
            unsafe { WinHttpReceiveResponse(request.0, null_mut()) },
            "no answer",
        )?;

        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        done(
            unsafe {
                WinHttpQueryHeaders(
                    request.0,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    null(),
                    (&raw mut status).cast(),
                    &raw mut size,
                    null_mut(),
                )
            },
            "no status",
        )?;

        let mut body = Vec::new();
        let mut part = [0u8; 16 * 1024];
        loop {
            let mut read = 0u32;
            done(
                unsafe {
                    WinHttpReadData(
                        request.0,
                        part.as_mut_ptr().cast(),
                        part.len() as u32,
                        &raw mut read,
                    )
                },
                "answer cut short",
            )?;
            if read == 0 {
                return Ok((status, body));
            }
            body.extend_from_slice(&part[..read as usize]);
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use soup3::prelude::*;

    pub(super) fn get(address: &str, accept: &str) -> Result<(u32, Vec<u8>), String> {
        let message = soup3::Message::new("GET", address).map_err(|e| e.to_string())?;
        let headers = message.request_headers().ok_or("no headers")?;
        headers.append("Accept", accept);
        let session = soup3::Session::builder()
            .user_agent(super::CLIENT)
            .timeout(u32::from(super::PATIENCE))
            .build();
        let body = session
            .send_and_read(&message, None::<&soup3::gio::Cancellable>)
            .map_err(|e| e.to_string())?;
        Ok((message.status_code(), body.to_vec()))
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    pub(super) fn get(_address: &str, _accept: &str) -> Result<(u32, Vec<u8>), String> {
        Err("not supported on this system".into())
    }
}
