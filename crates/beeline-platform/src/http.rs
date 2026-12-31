//! HTTPS downloads through WinHTTP, Windows' own HTTP stack: the system's TLS,
//! certificate checks and proxy settings apply, and no extra library is needed.
//! Blocking; call it from a worker thread only.

use std::ffi::c_void;
use std::sync::atomic::{Ordering, compiler_fence};

use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
    WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_RETRY_AFTER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WinHttpWriteData,
};
use windows_core::{HSTRING, PCWSTR, w};

/// HTTP request method for [`HttpClient::send`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpVerb {
    Get,
    Post,
    Put,
    Delete,
}

/// An HTTP response read to its end. Any status code is returned as an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpAnswer {
    pub status: u16,
    /// `Retry-After` in seconds, if sent as a number.
    pub retry_after: Option<u32>,
    pub body: Vec<u8>,
}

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

// SAFETY: synchronous WinHTTP handles are not bound to the creating thread and may be moved
// to and closed on another thread. `Handle` is not `Sync`, so it is never used concurrently.
unsafe impl Send for Handle {}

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
    disable_features: u32,
}

/// A request on its way. Must not outlive its [`Connection`].
pub(crate) struct Request<'a> {
    request: Handle,
    _connection: std::marker::PhantomData<&'a Connection>,
}

/// Formatted request header lines (UTF-16, no NUL), wiped when dropped so tokens don't linger.
struct HeaderLines(Vec<(Vec<u16>, u32)>);

impl Drop for HeaderLines {
    fn drop(&mut self) {
        for (line, _) in &mut self.0 {
            for unit in line {
                // SAFETY: `unit` is a valid, uniquely borrowed pointer to a `u16` in the buffer.
                unsafe { std::ptr::write_volatile(unit, 0) };
            }
        }
        compiler_fence(Ordering::SeqCst);
    }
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
            Ok(Self { connection, _session: session, redirects: true, disable_features: 0 })
        }
    }

    /// An answer that points elsewhere is an error, so everything stays on this server.
    pub(crate) fn without_redirects(self) -> Self {
        Self { redirects: false, ..self }
    }

    /// Disables automatic cookie handling and automatic authentication on requests.
    fn without_cookies_or_auth(self) -> Self {
        Self { disable_features: WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION, ..self }
    }

    /// Opens a request handle and applies the connection's options.
    fn open(&self, verb: PCWSTR, path: &str) -> Result<Handle, HttpError> {
        let path = HSTRING::from(path);
        // SAFETY: the connection handle is open as long as `self`; `verb` is a literal and
        // `path` lives through the call. Each option value is a `u32`, as documented.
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
            if self.disable_features != 0 {
                let disabled = self.disable_features.to_ne_bytes();
                WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&disabled))
                    .map_err(|_| HttpError::Unreachable)?;
            }
            Ok(request)
        }
    }

    /// Sends the head of a request; `body` bytes have to follow with [`Request::write`].
    fn send(&self, verb: PCWSTR, path: &str, body: u32) -> Result<Request<'_>, HttpError> {
        let request = self.open(verb, path)?;
        // SAFETY: `request` is an open handle from `WinHttpOpenRequest`; no optional data is passed.
        unsafe { WinHttpSendRequest(request.0, None, None, 0, body, 0) }.map_err(|_| HttpError::Unreachable)?;
        Ok(Request { request, _connection: std::marker::PhantomData })
    }

    /// Sends a request with explicit headers and an optional full body in one call.
    fn send_with(&self, verb: PCWSTR, path: &str, headers: &HeaderLines, body: &[u8]) -> Result<Request<'_>, HttpError> {
        let body_len = u32::try_from(body.len()).map_err(|_| HttpError::TooLarge)?;
        let request = self.open(verb, path)?;
        for (line, modifiers) in &headers.0 {
            if u32::try_from(line.len()).is_err() {
                return Err(HttpError::Unreachable);
            }
            // SAFETY: `request` is an open handle; `line` is valid UTF-16 whose length fits in `u32`.
            unsafe { WinHttpAddRequestHeaders(request.0, line, *modifiers) }.map_err(|_| HttpError::Unreachable)?;
        }
        let optional = (!body.is_empty()).then_some(body.as_ptr().cast());
        // SAFETY: `request` is an open handle; `body` outlives the blocking `WinHttpSendRequest`
        // call and has `body_len` bytes.
        unsafe { WinHttpSendRequest(request.0, None, optional, body_len, body_len, 0) }
            .map_err(|_| HttpError::Unreachable)?;
        Ok(Request { request, _connection: std::marker::PhantomData })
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

    /// Waits for the head of the answer and returns its status code.
    fn receive_status(&self) -> Result<u16, HttpError> {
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
        Ok(u16::try_from(status).unwrap_or(u16::MAX))
    }

    /// Waits for the head of the answer. Anything but status 200 is an error.
    pub(crate) fn answer(&self) -> Result<(), HttpError> {
        let status = self.receive_status()?;
        if status == 200 { Ok(()) } else { Err(HttpError::Status(status)) }
    }

    /// Waits for the head of the answer, returning any status and `Retry-After` in seconds.
    fn receive_head(&self) -> Result<(u16, Option<u32>), HttpError> {
        let status = self.receive_status()?;
        let mut buffer = [0u16; 32];
        let mut bytes = std::mem::size_of_val(&buffer) as u32;
        // SAFETY: an open request whose response headers arrived; `buffer` has `bytes` bytes
        // and `WinHttpQueryHeaders` writes at most that many bytes into it.
        let retry_after = unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                WINHTTP_QUERY_RETRY_AFTER,
                PCWSTR::null(),
                Some(buffer.as_mut_ptr().cast()),
                &mut bytes,
                std::ptr::null_mut(),
            )
        }
        .ok()
        .and_then(|()| {
            let units = (bytes as usize) / 2;
            let text = String::from_utf16(buffer.get(..units)?).ok()?;
            parse_retry_after(&text)
        });
        Ok((status, retry_after))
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

    /// Reads the entire body so the connection can be reused; fails with `TooLarge` past `max_bytes`.
    fn read_all(&self, max_bytes: usize) -> Result<Vec<u8>, HttpError> {
        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let read = self.read(&mut chunk)?;
            if read == 0 {
                return Ok(body);
            }
            if body.len().saturating_add(read) > max_bytes {
                return Err(HttpError::TooLarge);
            }
            body.extend_from_slice(&chunk[..read]);
        }
    }
}

/// A keep-alive connection to one HTTPS server, for several requests one after another. No redirects.
pub struct HttpClient {
    connection: Connection,
}

impl HttpClient {
    /// Nothing is sent yet. Every step of the requests (name lookup, connect, send, each read)
    /// times out after `timeout_ms`. Redirects, cookies and automatic authentication are disabled.
    pub fn new(host: &str, timeout_ms: i32) -> Result<Self, HttpError> {
        if host.is_empty() || host.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0)) {
            return Err(HttpError::Unreachable);
        }
        let connection = Connection::new(host, timeout_ms)?.without_redirects().without_cookies_or_auth();
        Ok(Self { connection })
    }

    /// Any status is an answer, not an error. `headers`: name and value; a CR, LF or 0 in one is an error
    /// (`HttpError::Unreachable`, nothing is sent). An empty PUT/POST sends `Content-Length: 0`.
    pub fn send(
        &self,
        verb: HttpVerb,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        max_bytes: usize,
    ) -> Result<HttpAnswer, HttpError> {
        if path.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0)) {
            return Err(HttpError::Unreachable);
        }
        let lines = format_headers(verb, headers, body.is_empty())?;
        let verb = match verb {
            HttpVerb::Get => w!("GET"),
            HttpVerb::Post => w!("POST"),
            HttpVerb::Put => w!("PUT"),
            HttpVerb::Delete => w!("DELETE"),
        };
        let request = self.connection.send_with(verb, path, &lines, body)?;
        drop(lines);
        let (status, retry_after) = request.receive_head()?;
        let body = request.read_all(max_bytes)?;
        Ok(HttpAnswer { status, retry_after, body })
    }
}

fn valid_header(name: &str, value: &str) -> bool {
    !name.is_empty()
        && !name.bytes().any(|b| !b.is_ascii_graphic() || b == b':')
        && !value.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0))
}

fn format_headers(verb: HttpVerb, headers: &[(&str, &str)], empty_body: bool) -> Result<HeaderLines, HttpError> {
    let mut lines = Vec::with_capacity(headers.len() + 1);
    let mut has_content_length = false;
    for &(name, value) in headers {
        if !valid_header(name, value) {
            return Err(HttpError::Unreachable);
        }
        if name.eq_ignore_ascii_case("content-length") {
            has_content_length = true;
        }
        let mut line = Vec::with_capacity(name.len() + 2 + value.len());
        line.extend(name.encode_utf16());
        line.extend(": ".encode_utf16());
        line.extend(value.encode_utf16());
        // REPLACE with an empty value deletes the header in WinHTTP, so use ADD only then.
        let modifiers = if value.is_empty() {
            WINHTTP_ADDREQ_FLAG_ADD
        } else {
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE
        };
        lines.push((line, modifiers));
    }
    if empty_body && matches!(verb, HttpVerb::Post | HttpVerb::Put) && !has_content_length {
        lines.push((
            "Content-Length: 0".encode_utf16().collect(),
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        ));
    }
    Ok(HeaderLines(lines))
}

fn parse_retry_after(value: &str) -> Option<u32> {
    value.trim().parse().ok()
}

/// `GET https://{host}{path}`; the body, if the status is 200 and it has at most
/// `max_bytes`. Every step (name lookup, connect, send, each read) times out
/// after `timeout_ms`. Redirects are followed, never from HTTPS to HTTP.
pub fn https_get(host: &str, path: &str, max_bytes: usize, timeout_ms: i32) -> Result<Vec<u8>, HttpError> {
    let connection = Connection::new(host, timeout_ms)?;
    let request = connection.get(path)?;
    request.answer()?;
    request.read_all(max_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_client_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<HttpClient>();
    }

    #[test]
    fn header_injection_is_refused_without_sending() {
        let Ok(client) = HttpClient::new("example.invalid", 1_000) else {
            panic!("handle setup is local");
        };
        for bad in [
            ("X-Test", "ok\r\nEvil: yes"),
            ("X-Test", "ok\nEvil: yes"),
            ("X-Test", "ok\rEvil: yes"),
            ("X-Test", "ok\0value"),
            ("Bad\r\nName", "value"),
            ("Bad\nName", "value"),
            ("Bad\0Name", "value"),
            ("Bad:Name", "value"),
            ("Bad Name", "value"),
            ("", "value"),
        ] {
            let result = client.send(HttpVerb::Get, "/", &[bad], &[], 1024);
            assert_eq!(result, Err(HttpError::Unreachable), "should reject {bad:?}");
        }
        assert_eq!(client.send(HttpVerb::Get, "/bad\r\npath", &[], &[], 1024), Err(HttpError::Unreachable));
        assert_eq!(client.send(HttpVerb::Get, "/bad\0path", &[], &[], 1024), Err(HttpError::Unreachable));
        assert!(HttpClient::new("", 1_000).is_err());
        assert!(HttpClient::new("bad\r\nhost", 1_000).is_err());
    }

    #[test]
    fn empty_put_and_post_add_content_length_zero() {
        let formatted = |verb: HttpVerb, headers: &[(&str, &str)], empty: bool| -> Result<Vec<String>, HttpError> {
            format_headers(verb, headers, empty)
                .map(|lines| lines.0.iter().map(|(units, _)| String::from_utf16_lossy(units)).collect())
        };
        assert_eq!(formatted(HttpVerb::Post, &[], true), Ok(vec!["Content-Length: 0".into()]));
        assert_eq!(
            formatted(HttpVerb::Put, &[("Authorization", "Bearer tok")], true),
            Ok(vec!["Authorization: Bearer tok".into(), "Content-Length: 0".into()])
        );
        assert_eq!(
            formatted(HttpVerb::Post, &[("Content-Length", "0")], true),
            Ok(vec!["Content-Length: 0".into()])
        );
        assert_eq!(formatted(HttpVerb::Post, &[], false), Ok(Vec::new()));
        assert_eq!(formatted(HttpVerb::Get, &[], true), Ok(Vec::new()));
        assert_eq!(formatted(HttpVerb::Delete, &[], true), Ok(Vec::new()));
    }

    #[test]
    fn parses_numeric_retry_after_only() {
        assert_eq!(parse_retry_after("30"), Some(30));
        assert_eq!(parse_retry_after(" 0 "), Some(0));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"), None);
        assert_eq!(parse_retry_after(""), None);
        assert_eq!(parse_retry_after("-5"), None);
        assert_eq!(parse_retry_after("99999999999999"), None);
    }
}
