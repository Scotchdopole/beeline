//! Signing in to Spotify in the browser, without a secret (Authorization Code with PKCE).
//! Beeline never sees the password: Spotify sends the browser back to a small server that
//! listens on this PC only, for one answer, while the sign-in is open.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use beeline_platform::{ComApartment, HttpClient, HttpVerb, open_spotify, random_bytes, sha256};
use beeline_spotify::{
    ACCOUNTS_HOST, Callback, TOKEN_PATH, Tokens, authorize_address, base64url, code_form, read_callback, read_tokens,
};

const WAIT: Duration = Duration::from_secs(5 * 60);
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// For a browser that connects and then says nothing.
const HEAD_WITHIN: Duration = Duration::from_secs(2);
const MAX_HEAD: usize = 8 * 1024;
const TIMEOUT_MS: i32 = 15_000;
pub const MAX_TOKENS: usize = 64 * 1024;
pub const FORM: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInError {
    /// Cancelled in Beeline: nothing to say.
    Cancelled,
    /// The user said no in the browser.
    Refused,
    TooLate,
    Offline,
    /// The browser, the local server or Windows' random numbers aren't available.
    Failed,
}

/// Blocks until the browser comes back, `cancel` is set or five minutes have passed.
pub fn sign_in(client_id: &str, cancel: &AtomicBool) -> Result<Tokens, SignInError> {
    let failed = SignInError::Failed;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| failed)?;
    let port = listener.local_addr().map_err(|_| failed)?.port();
    listener.set_nonblocking(true).map_err(|_| failed)?;

    let verifier = base64url(&random_bytes::<64>().ok_or(failed)?);
    let state = base64url(&random_bytes::<24>().ok_or(failed)?);
    let challenge = base64url(&sha256(verifier.as_bytes()).ok_or(failed)?);
    let address = authorize_address(client_id, port, &state, &challenge);
    let com = ComApartment::new().map_err(|_| failed)?;
    if !open_spotify(&com, &address) {
        return Err(failed);
    }

    let until = Instant::now() + WAIT;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(SignInError::Cancelled);
        }
        if Instant::now() > until {
            return Err(SignInError::TooLate);
        }
        let Ok((mut browser, _)) = listener.accept() else {
            std::thread::sleep(LOOK_EVERY);
            continue;
        };
        let callback = read_head(&mut browser).map_or(Callback::Other, |head| read_callback(&head, &state));
        match callback {
            Callback::Other => answer(&mut browser, "404 Not Found", "Nothing here", ""),
            Callback::Refused => {
                answer(&mut browser, "200 OK", "Not connected", "Beeline has no access to Spotify. You can close this tab.");
                return Err(SignInError::Refused);
            }
            Callback::Code(code) => {
                let tokens = exchange(&code_form(client_id, port, &code, &verifier));
                match &tokens {
                    Ok(_) => answer(&mut browser, "200 OK", "Connected", "Beeline can control Spotify now. You can close this tab."),
                    Err(_) => answer(&mut browser, "200 OK", "Not connected", "Something went wrong. Try again in Beeline."),
                }
                return tokens;
            }
        }
    }
}

fn exchange(form: &str) -> Result<Tokens, SignInError> {
    let client = HttpClient::new(ACCOUNTS_HOST, TIMEOUT_MS).map_err(|_| SignInError::Offline)?;
    let answer = client
        .send(HttpVerb::Post, TOKEN_PATH, &[FORM], form.as_bytes(), MAX_TOKENS)
        .map_err(|_| SignInError::Offline)?;
    let tokens = if answer.status == 200 { read_tokens(&answer.body) } else { None };
    // Without a refresh token the connection would end within the hour.
    tokens.filter(|tokens| tokens.refresh.is_some()).ok_or(SignInError::Refused)
}

/// The head of the browser's request, up to the empty line.
fn read_head(browser: &mut TcpStream) -> Option<String> {
    browser.set_nonblocking(false).ok()?;
    browser.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    let until = Instant::now() + HEAD_WITHIN;
    let mut head = Vec::new();
    let mut part = [0u8; 1024];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = browser.read(&mut part).ok().filter(|read| *read > 0)?;
        head.extend_from_slice(&part[..read]);
        if head.len() > MAX_HEAD || Instant::now() > until {
            return None;
        }
    }
    String::from_utf8(head).ok()
}

/// `title` and `text` are Beeline's own words, never something from the request.
fn answer(browser: &mut TcpStream, status: &str, title: &str, text: &str) {
    let page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Beeline</title><style>\
         body{{margin:0;height:100vh;display:grid;place-content:center;text-align:center;background:#1f1f23;\
         color:#fffffff2;font:16px 'Segoe UI Variable Text','Segoe UI',sans-serif}}h1{{font-size:28px;margin:0 0 8px}}\
         p{{margin:0;color:#ffffff99}}</style><h1>{title}</h1><p>{text}</p></html>"
    );
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\r\n",
        page.len()
    );
    let _ = browser.set_write_timeout(Some(HEAD_WITHIN));
    let _ = browser.write_all(head.as_bytes()).and_then(|()| browser.write_all(page.as_bytes()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_server_reads_one_request_and_answers() -> std::io::Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let browser = std::thread::spawn(move || -> std::io::Result<String> {
            let mut stream = TcpStream::connect(address)?;
            stream.write_all(b"GET /callback?code=abc&state=xyz HTTP/1.1\r\n")?;
            stream.write_all(b"Host: 127.0.0.1\r\n\r\n")?;
            let mut page = String::new();
            stream.read_to_string(&mut page)?;
            Ok(page)
        });
        let (mut stream, _) = listener.accept()?;
        let head = read_head(&mut stream).unwrap_or_default();
        assert_eq!(read_callback(&head, "xyz"), Callback::Code("abc".into()));
        assert_eq!(read_callback(&head, "other"), Callback::Other);
        answer(&mut stream, "200 OK", "Connected", "Done");
        drop(stream);
        let page = browser.join().map_err(|_| std::io::Error::other("the browser thread stopped"))??;
        assert!(page.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(page.contains("<h1>Connected</h1>") && !page.contains("abc"));
        Ok(())
    }
}
