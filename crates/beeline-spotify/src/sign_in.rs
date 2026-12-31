//! Sign-in without a client secret (Authorization Code with PKCE), token exchange and refresh.

use std::fmt;

use serde::Deserialize;

pub const ACCOUNTS_HOST: &str = "accounts.spotify.com";
pub const API_HOST: &str = "api.spotify.com";
pub const TOKEN_PATH: &str = "/api/token";
/// What the user registers in Spotify's dashboard. A PKCE request may use any port.
pub const REGISTERED_REDIRECT: &str = "http://127.0.0.1:8000/callback";

/// Permissions Beeline asks Spotify for during sign-in.
const SCOPES: &str = "playlist-read-private user-read-playback-state user-read-currently-playing user-read-recently-played user-modify-playback-state user-library-read user-library-modify";

/// Longest authorization code accepted from the local callback.
const MAX_CODE_BYTES: usize = 2048;

/// A Client ID as pasted (trimmed, lower-cased); `None` unless it is exactly 32 hex digits.
pub fn client_id(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.len() == 32 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(trimmed.to_ascii_lowercase())
    } else {
        None
    }
}

/// base64url without padding.
pub fn base64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    let (chunks, remainder) = bytes.as_chunks::<3>();
    for &[b0, b1, b2] in chunks {
        let (b0, b1, b2) = (usize::from(b0), usize::from(b1), usize::from(b2));
        out.push(char::from(TABLE[b0 >> 2]));
        out.push(char::from(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)]));
        out.push(char::from(TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)]));
        out.push(char::from(TABLE[b2 & 0x3f]));
    }
    match remainder {
        [b0] => {
            let b0 = usize::from(*b0);
            out.push(char::from(TABLE[b0 >> 2]));
            out.push(char::from(TABLE[(b0 & 0x03) << 4]));
        }
        [b0, b1] => {
            let (b0, b1) = (usize::from(*b0), usize::from(*b1));
            out.push(char::from(TABLE[b0 >> 2]));
            out.push(char::from(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)]));
            out.push(char::from(TABLE[(b1 & 0x0f) << 2]));
        }
        _ => {}
    }
    out
}

/// Percent-encodes everything but unreserved characters (RFC 3986), UTF-8 bytes.
pub fn encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

/// `http://127.0.0.1:{port}/callback`
pub fn redirect_address(port: u16) -> String {
    format!("http://127.0.0.1:{port}/callback")
}

/// Full `https://accounts.spotify.com/authorize?...` address. `challenge` = `base64url(sha256(verifier))`.
/// Scopes: `playlist-read-private user-read-playback-state user-read-currently-playing
/// user-modify-playback-state user-library-read user-library-modify`.
pub fn authorize_address(client_id: &str, port: u16, state: &str, challenge: &str) -> String {
    format!(
        "https://{ACCOUNTS_HOST}/authorize?client_id={}&response_type=code&redirect_uri={}&state={}&scope={}&code_challenge_method=S256&code_challenge={}",
        encode(client_id),
        encode(&redirect_address(port)),
        encode(state),
        encode(SCOPES),
        encode(challenge),
    )
}

/// Form body for `POST https://accounts.spotify.com/api/token` exchanging an authorization code.
pub fn code_form(client_id: &str, port: u16, code: &str, verifier: &str) -> String {
    format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
        encode(code),
        encode(&redirect_address(port)),
        encode(client_id),
        encode(verifier),
    )
}

/// Form body for `POST https://accounts.spotify.com/api/token` refreshing an access token.
pub fn refresh_form(client_id: &str, refresh_token: &str) -> String {
    format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        encode(refresh_token),
        encode(client_id),
    )
}

/// What the browser asked the small local server for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Callback {
    Code(String),
    /// The user said no, or Spotify refused.
    Refused,
    /// Something else, e.g. `/favicon.ico` or a wrong `state`: answer 404 and keep waiting.
    Other,
}

/// `head`: the request as received (`"GET /callback?code=..&state=.. HTTP/1.1\r\n..."`). Only GET,
/// only the path `/callback`, `state` must match exactly (otherwise `Other`). Percent-decodes the
/// values. A code is accepted only if non-empty, at most 2048 bytes and all printable ASCII.
pub fn read_callback(head: &str, state: &str) -> Callback {
    let Some(line) = head.lines().next() else {
        return Callback::Other;
    };
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next()) else {
        return Callback::Other;
    };
    if parts.next().is_some() || method != "GET" || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
        return Callback::Other;
    }
    if target.contains('#') {
        return Callback::Other;
    }
    let Some((path, query)) = target.split_once('?') else {
        return Callback::Other;
    };
    if path != "/callback" {
        return Callback::Other;
    }

    let mut got_state: Option<String> = None;
    let mut got_code: Option<String> = None;
    let mut has_error = false;

    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let Some(key) = percent_decode(raw_key) else {
            return Callback::Other;
        };
        let Some(value) = percent_decode(raw_value) else {
            return Callback::Other;
        };
        match key.as_str() {
            "state" => {
                if got_state.replace(value).is_some() {
                    return Callback::Other;
                }
            }
            "code" => {
                if got_code.replace(value).is_some() {
                    return Callback::Other;
                }
            }
            "error" => {
                has_error = true;
            }
            _ => {}
        }
    }

    if !got_state.as_deref().is_some_and(|got| constant_time_eq(got.as_bytes(), state.as_bytes())) {
        return Callback::Other;
    }
    if has_error {
        return Callback::Refused;
    }
    match got_code {
        Some(code)
            if !code.is_empty()
                && code.len() <= MAX_CODE_BYTES
                && code.bytes().all(|b| matches!(b, 0x20..=0x7E)) =>
        {
            Callback::Code(code)
        }
        _ => Callback::Other,
    }
}

/// Access and optional refresh token returned by Spotify's token endpoint.
#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access: String,
    /// Seconds.
    pub expires_in: u64,
    /// A new one, if sent.
    pub refresh: Option<String>,
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tokens")
            .field("access", &"<redacted>")
            .field("expires_in", &self.expires_in)
            .field("refresh", &self.refresh.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

#[derive(Deserialize)]
struct RawTokens {
    access_token: String,
    expires_in: u64,
    #[serde(default)]
    refresh_token: Option<String>,
}

/// Tokens must be non-empty printable ASCII without spaces (they go into a header).
pub fn read_tokens(json: &[u8]) -> Option<Tokens> {
    let raw: RawTokens = serde_json::from_slice(json).ok()?;
    if !is_header_token(&raw.access_token) {
        return None;
    }
    if let Some(refresh) = raw.refresh_token.as_deref()
        && !is_header_token(refresh)
    {
        return None;
    }
    Some(Tokens { access: raw.access_token, expires_in: raw.expires_in, refresh: raw.refresh_token })
}

fn is_header_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic())
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex_value(*bytes.get(i + 1)?)?;
            let lo = hex_value(*bytes.get(i + 2)?)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_id_accepts_32_hex_digits_trimmed_and_lowercased() {
        assert_eq!(
            client_id("  0123456789ABCDEFabcdef0123456789 \n"),
            Some("0123456789abcdefabcdef0123456789".to_owned())
        );
        for bad in [
            "",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789abcdef0123456789abcdeg",
            "01234567-89ab-cdef-0123-456789ab",
            "0123456789abcdef 123456789abcdef",
        ] {
            assert_eq!(client_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn base64url_matches_rfc_7636_appendix_b() {
        // RFC 7636 Appendix B: verifier octets and SHA-256 challenge octets.
        let verifier_bytes = [
            116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212,
            37, 77, 105, 214, 191, 240, 91, 88, 5, 88, 83, 132, 141, 121,
        ];
        assert_eq!(base64url(&verifier_bytes), "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");

        let challenge_bytes = [
            19, 211, 30, 150, 26, 26, 216, 236, 47, 22, 177, 12, 76, 152, 46, 8, 118, 168, 120,
            173, 109, 241, 68, 86, 110, 225, 137, 74, 203, 112, 249, 195,
        ];
        assert_eq!(base64url(&challenge_bytes), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");

        // Remainders 0, 1, 2 and the '-' / '_' characters without padding.
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(&[0xfb, 0xff, 0xbf]), "-_-_");
    }

    #[test]
    fn encode_keeps_unreserved_and_encodes_czech_and_spaces() {
        assert_eq!(encode("AZaz09-._~"), "AZaz09-._~");
        assert_eq!(encode("hello world"), "hello%20world");
        assert_eq!(encode("Příliš žluťoučký kůň"), "P%C5%99%C3%ADli%C5%A1%20%C5%BElu%C5%A5ou%C4%8Dk%C3%BD%20k%C5%AF%C5%88");
        assert_eq!(encode("a+b&c=d/e:f?g#h"), "a%2Bb%26c%3Dd%2Fe%3Af%3Fg%23h");
    }

    #[test]
    fn builds_authorize_and_token_forms() {
        assert_eq!(redirect_address(54321), "http://127.0.0.1:54321/callback");

        let url = authorize_address(
            "0123456789abcdef0123456789abcdef",
            54321,
            "st_1-2",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        );
        assert_eq!(
            url,
            "https://accounts.spotify.com/authorize\
            ?client_id=0123456789abcdef0123456789abcdef\
            &response_type=code\
            &redirect_uri=http%3A%2F%2F127.0.0.1%3A54321%2Fcallback\
            &state=st_1-2\
            &scope=playlist-read-private%20user-read-playback-state%20user-read-currently-playing%20user-read-recently-played%20user-modify-playback-state%20user-library-read%20user-library-modify\
            &code_challenge_method=S256\
            &code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );

        assert_eq!(
            code_form("cid", 8000, "a+b", "ver_1"),
            "grant_type=authorization_code&code=a%2Bb&redirect_uri=http%3A%2F%2F127.0.0.1%3A8000%2Fcallback&client_id=cid&code_verifier=ver_1"
        );
        assert_eq!(
            refresh_form("cid", "ref/tok"),
            "grant_type=refresh_token&refresh_token=ref%2Ftok&client_id=cid"
        );
    }

    #[test]
    fn callback_parsing_handles_valid_refused_and_hostile_inputs() {
        let ok = "GET /callback?code=AQB-1_2&state=my_state HTTP/1.1\r\nHost: 127.0.0.1:8000\r\n\r\n";
        assert_eq!(read_callback(ok, "my_state"), Callback::Code("AQB-1_2".to_owned()));

        // Reversed order and percent-encoded values.
        let encoded = "GET /callback?state=st%5F1&code=ab%2Dcd&ignored=1 HTTP/1.0\r\n\r\n";
        assert_eq!(read_callback(encoded, "st_1"), Callback::Code("ab-cd".to_owned()));

        // User denied access.
        let denied = "GET /callback?error=access_denied&state=my_state HTTP/1.1\r\n\r\n";
        assert_eq!(read_callback(denied, "my_state"), Callback::Refused);

        // Wrong state, other paths, wrong verb, truncated or malformed inputs.
        for bad in [
            "GET /callback?code=abc&state=wrong HTTP/1.1\r\n\r\n",
            "GET /callback?error=access_denied&state=wrong HTTP/1.1\r\n\r\n",
            "GET /callback?code=abc HTTP/1.1\r\n\r\n",
            "GET /favicon.ico HTTP/1.1\r\n\r\n",
            "GET /callback/?code=abc&state=my_state HTTP/1.1\r\n\r\n",
            "GET /other?code=abc&state=my_state HTTP/1.1\r\n\r\n",
            "POST /callback?code=abc&state=my_state HTTP/1.1\r\n\r\n",
            "HEAD /callback?code=abc&state=my_state HTTP/1.1\r\n\r\n",
            "",
            "GET",
            "GET /callback?code=abc&state=my_state",
            "GET /callback?code=abc&state=my_state HTTP/1.",
            "GET /callback?code=abc&state=my_state HTTP/1.1 extra\r\n",
            "GET /callback?code=ab%2&state=my_state HTTP/1.1\r\n",
            "GET /callback?code=ab%ZZ&state=my_state HTTP/1.1\r\n",
            "GET /callback?code=%FF&state=my_state HTTP/1.1\r\n",
            "GET /callback?code=&state=my_state HTTP/1.1\r\n",
            "GET /callback?code=abc%0Adef&state=my_state HTTP/1.1\r\n",
            "GET /callback?code=abc%7F&state=my_state HTTP/1.1\r\n",
            "GET /callback?code=abc%C3%A1&state=my_state HTTP/1.1\r\n",
            "GET /callback?code=a&code=b&state=my_state HTTP/1.1\r\n",
            "GET /callback?code=a&state=my_state&state=my_state HTTP/1.1\r\n",
            "GET /callback?code=a&state=my_state#frag HTTP/1.1\r\n",
            "GET /callback?state=my_state HTTP/1.1\r\n",
        ] {
            assert_eq!(read_callback(bad, "my_state"), Callback::Other, "{bad}");
        }

        let max_code = "a".repeat(2048);
        let at_limit = format!("GET /callback?code={max_code}&state=s HTTP/1.1\r\n\r\n");
        assert_eq!(read_callback(&at_limit, "s"), Callback::Code(max_code));

        let too_long = format!("GET /callback?code={}&state=s HTTP/1.1\r\n\r\n", "a".repeat(2049));
        assert_eq!(read_callback(&too_long, "s"), Callback::Other);
    }

    #[test]
    fn tokens_parse_and_debug_never_leaks_secrets() {
        let json = br#"{"access_token":"BQSecretAccess","expires_in":3600,"refresh_token":"AQSecretRefresh","token_type":"Bearer"}"#;
        let Some(tokens) = read_tokens(json) else {
            panic!("expected tokens");
        };
        assert_eq!(tokens.access, "BQSecretAccess");
        assert_eq!(tokens.expires_in, 3600);
        assert_eq!(tokens.refresh.as_deref(), Some("AQSecretRefresh"));

        let debug = format!("{tokens:?}");
        assert!(!debug.contains("BQSecretAccess"), "{debug}");
        assert!(!debug.contains("AQSecretRefresh"), "{debug}");
        assert!(debug.contains("3600"), "{debug}");

        // Refresh token is optional.
        let without_refresh = br#"{"access_token":"BQOnlyAccess","expires_in":1800}"#;
        assert_eq!(
            read_tokens(without_refresh),
            Some(Tokens { access: "BQOnlyAccess".to_owned(), expires_in: 1800, refresh: None })
        );

        // Reject invalid or unsafe tokens.
        for bad in [
            b"{}".as_slice(),
            br#"{"access_token":"","expires_in":3600}"#,
            br#"{"access_token":"has space","expires_in":3600}"#,
            br#"{"access_token":"bad\r\nHeader: x","expires_in":3600}"#,
            br#"{"access_token":"nonascii\u00e9","expires_in":3600}"#,
            br#"{"access_token":"good","expires_in":3600,"refresh_token":""}"#,
            br#"{"access_token":"good","expires_in":3600,"refresh_token":"bad token"}"#,
            br#"{"access_token":"good","expires_in":-1}"#,
        ] {
            assert_eq!(read_tokens(bad), None);
        }
    }
}
