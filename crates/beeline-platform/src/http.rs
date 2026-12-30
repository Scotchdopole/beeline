//! HTTPS downloads through WinHTTP, Windows' own HTTP stack: the system's TLS,
//! certificate checks and proxy settings apply, and no extra library is needed.
//! Blocking; call it from a worker thread only.

use std::ffi::c_void;

use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WinHttpWriteData,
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

/// A connection to one server. Requests one after another share it while each answer is read to its end.
pub(crate) struct Connection {
    // Dropped in this order: a connection before its session.
    connection: Handle,
    _session: Handle,
    redirects: bool,
}

/// A request on its way. Must not outlive its [`Connection`].
pub(crate) struct Request<'a> {
    request: Handle,
    _connection: std::marker::PhantomData<&'a Connection>,
}

impl Connection {
    /// Nothing is sent yet. Every step of the requests (name lookup, connect, send, each read)
    /// times out after `timeout_ms`. Redirects are followed, never from HTTPS to HTTP.
    pub(crate) fn new(host: &str, timeout_ms: i32) -> Result<Self, HttpError> {
        let host = HSTRING::from(host);
        // SAFETY: plain WinHTTP calls in the documented order; the strings live through the
        // calls and each handle is owned by a `Handle`, which closes it.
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
            Ok(Self { connection, _session: session, redirects: true })
        }
    }

    /// An answer that points elsewhere is an error, so everything stays on this server.
    pub(crate) fn without_redirects(self) -> Self {
        Self { redirects: false, ..self }
    }

    /// Sends the head of a request; `body` bytes have to follow with [`Request::write`].
    fn send(&self, verb: PCWSTR, path: &str, body: u32) -> Result<Request<'_>, HttpError> {
        let path = HSTRING::from(path);
        // SAFETY: the connection handle is open as long as `self`; `verb` is a literal and
        // `path` lives through the call. The option is a u32, as documented. No optional data is passed.
        unsafe {
            let request = Handle::new(WinHttpOpenRequest(
                self.connection.0,
                verb,
                &path,
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            if !self.redirects {
                let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
                WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&never))
                    .map_err(|_| HttpError::Unreachable)?;
            }
            WinHttpSendRequest(request.0, None, None, 0, body, 0).map_err(|_| HttpError::Unreachable)?;
            Ok(Request { request, _connection: std::marker::PhantomData })
        }
    }

    pub(crate) fn get(&self, path: &str) -> Result<Request<'_>, HttpError> {
        self.send(w!("GET"), path, 0)
    }

    pub(crate) fn post(&self, path: &str, body: u32) -> Result<Request<'_>, HttpError> {
        self.send(w!("POST"), path, body)
    }
}

impl Request<'_> {
    /// Sends the next part of the body.
    pub(crate) fn write(&self, part: &[u8]) -> Result<(), HttpError> {
        let mut written: u32 = 0;
        let length = u32::try_from(part.len()).map_err(|_| HttpError::TooLarge)?;
        // SAFETY: an open request; `part` and `written` live through the blocking call.
        unsafe { WinHttpWriteData(self.request.0, Some(part.as_ptr().cast()), length, &mut written) }
            .map_err(|_| HttpError::Unreachable)?;
        if written == length { Ok(()) } else { Err(HttpError::Unreachable) }
    }

    /// Waits for the head of the answer. Anything but status 200 is an error.
    pub(crate) fn answer(&self) -> Result<(), HttpError> {
        let mut status: u32 = 0;
        let mut length = std::mem::size_of::<u32>() as u32;
        // SAFETY: an open request that was sent; the out-pointers point to locals of the
        // size passed.
        unsafe {
            WinHttpReceiveResponse(self.request.0, std::ptr::null_mut()).map_err(|_| HttpError::Unreachable)?;
            WinHttpQueryHeaders(
                self.request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &mut length,
                std::ptr::null_mut(),
            )
            .map_err(|_| HttpError::Unreachable)?;
        }
        if status == 200 { Ok(()) } else { Err(HttpError::Status(u16::try_from(status).unwrap_or(u16::MAX))) }
    }

    /// Reads the next part of the answer; 0 at its end.
    pub(crate) fn read(&self, buffer: &mut [u8]) -> Result<usize, HttpError> {
        let mut read: u32 = 0;
        let length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: an open request whose answer arrived; `buffer` has at least `length` bytes
        // and lives through the blocking call, like `read`.
        unsafe { WinHttpReadData(self.request.0, buffer.as_mut_ptr().cast(), length, &mut read) }
            .map_err(|_| HttpError::Unreachable)?;
        Ok(read as usize)
    }
}

/// `GET https://{host}{path}`; the body, if the status is 200 and it has at most
/// `max_bytes`. Every step (name lookup, connect, send, each read) times out
/// after `timeout_ms`. Redirects are followed, never from HTTPS to HTTP.
pub fn https_get(host: &str, path: &str, max_bytes: usize, timeout_ms: i32) -> Result<Vec<u8>, HttpError> {
    let connection = Connection::new(host, timeout_ms)?;
    let request = connection.get(path)?;
    request.answer()?;
    let mut body = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let read = request.read(&mut chunk)?;
        if read == 0 {
            return Ok(body);
        }
        body.extend_from_slice(&chunk[..read]);
        if body.len() > max_bytes {
            return Err(HttpError::TooLarge);
        }
    }
}
