//! The plain-Rust half of the cloud copy: sign-in URLs (authorization code with PKCE), token
//! answers, the groups in an access token, the links to the employee's page. Tested natively.

use nanny_crypto::{Key, b64url, digest, unb64url};
use serde::Deserialize;

/// What this site was built to talk to (all three set, or the cloud copy is not offered).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// The API origin, like `https://abc.execute-api.us-west-2.amazonaws.com`.
    pub api: &'static str,
    /// The Cognito sign-in origin, like `https://prefix.auth.us-west-2.amazoncognito.com`.
    pub domain: &'static str,
    pub client_id: &'static str,
}

impl Config {
    pub fn of(
        api: Option<&'static str>,
        domain: Option<&'static str>,
        client_id: Option<&'static str>,
    ) -> Option<Config> {
        let clean = |s: Option<&'static str>| {
            s.map(|s| s.trim().trim_end_matches('/'))
                .filter(|s| !s.is_empty())
        };
        let https = |s: &str| s.starts_with("https://") || s.starts_with("http://127.0.0.1");
        let (api, domain, client_id) = (clean(api)?, clean(domain)?, clean(client_id)?);
        (https(api) && https(domain)).then_some(Config {
            api,
            domain,
            client_id,
        })
    }

    /// Where to send the browser to sign in. `redirect` is this page (origin and path).
    pub fn authorize_url(&self, redirect: &str, state: &str, verifier: &str) -> String {
        format!(
            "{}/oauth2/authorize?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&code_challenge_method=S256&code_challenge={}",
            self.domain,
            enc(self.client_id),
            enc(redirect),
            enc("openid email"),
            enc(state),
            challenge(verifier)
        )
    }

    pub fn token_url(&self) -> String {
        format!("{}/oauth2/token", self.domain)
    }

    /// The form body that trades the code for tokens.
    pub fn code_form(&self, code: &str, redirect: &str, verifier: &str) -> String {
        format!(
            "grant_type=authorization_code&client_id={}&code={}&redirect_uri={}&code_verifier={}",
            enc(self.client_id),
            enc(code),
            enc(redirect),
            enc(verifier)
        )
    }

    pub fn refresh_form(&self, refresh_token: &str) -> String {
        format!(
            "grant_type=refresh_token&client_id={}&refresh_token={}",
            enc(self.client_id),
            enc(refresh_token)
        )
    }

    /// Ends the Cognito session too, then comes back to `redirect`.
    pub fn logout_url(&self, redirect: &str) -> String {
        format!(
            "{}/logout?client_id={}&logout_uri={}",
            self.domain,
            enc(self.client_id),
            enc(redirect)
        )
    }

    /// Cognito's page that adds a passkey (Face ID, fingerprint) to the account signed in there,
    /// then comes back to `redirect`.
    pub fn passkey_url(&self, redirect: &str) -> String {
        format!(
            "{}/passkeys/add?client_id={}&redirect_uri={}",
            self.domain,
            enc(self.client_id),
            enc(redirect)
        )
    }

    /// The hosts the page may call for the cloud copy.
    pub fn allows(&self, url: &str) -> bool {
        [self.api, self.domain]
            .iter()
            .any(|o| url.starts_with(&format!("{o}/")))
    }
}

/// Percent-encoding for query values (RFC 3986 unreserved characters pass).
pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// PKCE S256: base64url(SHA-256(verifier)).
pub fn challenge(verifier: &str) -> String {
    b64url(&digest(verifier.as_bytes()))
}

/// What Cognito's token endpoint answers.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TokenAnswer {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default = "an_hour")]
    pub expires_in: u32,
}

fn an_hour() -> u32 {
    3600
}

/// The groups claim of an access token, read for the page only (the API checks the token).
pub fn groups(access_token: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Claims {
        #[serde(rename = "cognito:groups", default)]
        groups: Vec<String>,
    }
    access_token
        .split('.')
        .nth(1)
        .and_then(unb64url)
        .and_then(|b| serde_json::from_slice::<Claims>(&b).ok())
        .map(|c| c.groups)
        .unwrap_or_default()
}

/// What signed-in account this is, for the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Writer,
    Reader,
    /// Signed in but in no group yet.
    Neither,
}

impl Role {
    pub fn of(groups: &[String]) -> Role {
        if groups.iter().any(|g| g == "writer") {
            Role::Writer
        } else if groups.iter().any(|g| g == "reader") {
            Role::Reader
        } else {
            Role::Neither
        }
    }
}

/// The employee's link: her page, with her key in the fragment (never sent to any server).
pub fn her_link(page: &str, key: &Key) -> String {
    format!("{page}#/mine?key={}", key.to_link_text())
}

/// A text message to start about one statement. No number: her phone asks who to send it to, so
/// the app never needs one.
pub fn question_link(date: &str) -> String {
    let body = format!("Hi! I have a question about my pay for {date}.");
    format!("sms:?&body={}", enc(&body))
}

/// The key in a `#/mine?key=…` fragment, if that is what the fragment is.
pub fn key_in_fragment(hash: &str) -> Option<Option<Key>> {
    let rest = hash.strip_prefix("#/mine?")?;
    let value = rest
        .split('&')
        .find_map(|kv| kv.strip_prefix("key="))
        .unwrap_or("");
    Some(Key::from_link_text(value))
}

/// The answer in `?code=…&state=…` (or `?error=…`) after Cognito's sign-in page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeAnswer {
    Code(String),
    Error(String),
}

/// Read a sign-in answer from the query string, checking `state` against the one sent.
/// `None` when the query is not a sign-in answer.
pub fn code_answer(query: &str, expected_state: Option<&str>) -> Option<CodeAnswer> {
    let q = query.strip_prefix('?').unwrap_or(query);
    let get = |name: &str| {
        q.split('&')
            .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
            .map(decode)
    };
    let (code, error) = (get("code"), get("error"));
    if code.is_none() && error.is_none() {
        return None;
    }
    if expected_state.is_none() || get("state").as_deref() != expected_state {
        return Some(CodeAnswer::Error(
            "the sign-in answer did not match this page; try again".into(),
        ));
    }
    if let Some(e) = error {
        return Some(CodeAnswer::Error(e));
    }
    Some(CodeAnswer::Code(code.unwrap_or_default()))
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::of(
            Some("https://api.test.example/"),
            Some("https://auth.test.example"),
            Some("client123"),
        )
        .unwrap()
    }

    #[test]
    fn config_needs_all_three_over_https() {
        assert!(Config::of(None, Some("https://a"), Some("c")).is_none());
        assert!(Config::of(Some(""), Some("https://a"), Some("c")).is_none());
        assert!(Config::of(Some("http://evil"), Some("https://a"), Some("c")).is_none());
        assert_eq!(cfg().api, "https://api.test.example");
    }

    #[test]
    fn pkce_challenge_matches_rfc_7636() {
        // Appendix B of RFC 7636.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn urls_and_forms() {
        let c = cfg();
        let u = c.authorize_url("https://site.example/app/", "st", "ver");
        assert!(u.starts_with(
            "https://auth.test.example/oauth2/authorize?response_type=code&client_id=client123"
        ));
        assert!(u.contains("redirect_uri=https%3A%2F%2Fsite.example%2Fapp%2F"));
        assert!(u.contains("scope=openid%20email"));
        assert!(u.contains("code_challenge_method=S256&code_challenge="));
        assert!(!u.contains("ver&"), "the verifier itself never leaves");
        assert_eq!(
            c.code_form("abc", "https://s/", "v"),
            "grant_type=authorization_code&client_id=client123&code=abc&redirect_uri=https%3A%2F%2Fs%2F&code_verifier=v"
        );
        assert!(c.allows("https://api.test.example/v1/owner"));
        assert!(c.allows("https://auth.test.example/oauth2/token"));
        assert!(!c.allows("https://api.test.example.evil/v1"));
        assert!(!c.allows("https://www.googleapis.com/drive"));
    }

    #[test]
    fn passkey_and_question_links() {
        assert_eq!(
            cfg().passkey_url("https://s/"),
            "https://auth.test.example/passkeys/add?client_id=client123&redirect_uri=https%3A%2F%2Fs%2F"
        );
        assert_eq!(
            question_link("June 26"),
            "sms:?&body=Hi%21%20I%20have%20a%20question%20about%20my%20pay%20for%20June%2026."
        );
    }

    #[test]
    fn groups_come_from_the_access_token_payload() {
        let payload = b64url(br#"{"sub":"x","cognito:groups":["writer"]}"#);
        assert_eq!(
            groups(&format!("h.{payload}.s")),
            vec!["writer".to_string()]
        );
        assert_eq!(Role::of(&groups(&format!("h.{payload}.s"))), Role::Writer);
        assert!(groups("garbage").is_empty());
        assert_eq!(Role::of(&[]), Role::Neither);
        assert_eq!(Role::of(&["reader".into()]), Role::Reader);
    }

    #[test]
    fn her_link_round_trips_through_the_fragment() {
        let k = Key::from_bytes(&[9; 32]).unwrap();
        let link = her_link("https://site.example/app/", &k);
        let hash = &link[link.find('#').unwrap()..];
        assert_eq!(key_in_fragment(hash), Some(Some(k)));
        assert_eq!(key_in_fragment("#/mine"), None);
        assert_eq!(key_in_fragment("#/mine?key=bad"), Some(None));
        assert_eq!(key_in_fragment("#/settings"), None);
    }

    #[test]
    fn code_answers_are_checked_against_state() {
        assert_eq!(code_answer("", Some("s")), None);
        assert_eq!(code_answer("?x=1", Some("s")), None);
        assert_eq!(
            code_answer("?code=a%2Bb&state=s", Some("s")),
            Some(CodeAnswer::Code("a+b".into()))
        );
        assert!(matches!(
            code_answer("?code=a&state=t", Some("s")),
            Some(CodeAnswer::Error(_))
        ));
        assert!(matches!(
            code_answer("?code=a&state=s", None),
            Some(CodeAnswer::Error(_))
        ));
        assert_eq!(
            code_answer("?error=access_denied&state=s", Some("s")),
            Some(CodeAnswer::Error("access_denied".into()))
        );
    }
}
