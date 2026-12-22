//! HTTPS downloads through WinHTTP, Windows' own HTTP stack: the system's TLS,
//! certificate checks and proxy settings apply, and no extra library is needed.
//! Blocking; call it from a worker thread only.

use std::ffi::c_void;

use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows_core::{HSTRING, PCWSTR, w};

/// Why a download failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpError {
    /// No connection, name lookup or TLS failed, or it timed out.
    Unreachable,
    /// The server answered with this HTTP status instead of 200.
    Status(u16),
    /// The answer was larger than allowed.
    TooLarge,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable => f.write_str("the server couldn't be reached"),
            Self::Status(status) => write!(f, "the server answered {status}"),
            Self::TooLarge => f.write_str("the answer was too large"),
        }
    }
}

impl std::error::Error for HttpError {}

/// A WinHTTP handle, closed when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Handle, HttpError> {
        if raw.is_null() { Err(HttpError::Unreachable) } else { Ok(Handle(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a valid handle from WinHttpOpen/Connect/OpenRequest, closed once.
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// `GET https://{host}{path}`; the body, if the status is 200 and it has at most
/// `max_bytes`. Every step (name lookup, connect, send, each read) times out
/// after `timeout_ms`. Redirects are followed, never from HTTPS to HTTP.
pub fn https_get(host: &str, path: &str, max_bytes: usize, timeout_ms: i32) -> Result<Vec<u8>, HttpError> {
    let (host, path) = (HSTRING::from(host), HSTRING::from(path));
    // SAFETY: plain WinHTTP calls in the documented order. Every handle is owned by
    // a `Handle` and closed when it goes out of scope (request before connection
    // before session, by declaration order in reverse); out-pointers point to
    // locals of the size passed.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("Beeline"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms)
            .map_err(|_| HttpError::Unreachable)?;
        let connection = Handle::new(WinHttpConnect(session.0, &host, INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &path,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|_| HttpError::Unreachable)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| HttpError::Unreachable)?;

        let mut status: u32 = 0;
        let mut length = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut length,
            std::ptr::null_mut(),
        )
        .map_err(|_| HttpError::Unreachable)?;
        if status != 200 {
            return Err(HttpError::Status(u16::try_from(status).unwrap_or(u16::MAX)));
        }

        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read: u32 = 0;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read)
                .map_err(|_| HttpError::Unreachable)?;
            if read == 0 {
                return Ok(body);
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > max_bytes {
                return Err(HttpError::TooLarge);
            }
        }
    }
}
