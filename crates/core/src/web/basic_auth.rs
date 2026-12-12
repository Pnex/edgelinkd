//! HTTP basic authentication of the node routes and of the static files: upstream
//! `basicAuthMiddleware` of `node-red/red.js`, for `httpNodeAuth`, `httpStaticAuth` and
//! `httpAdminAuth`. Also the password check of `adminAuth` users (bcrypt, as upstream).

use std::sync::Mutex;

use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::PnexFlowError;

/// The `WWW-Authenticate` header of a refused request.
pub const CHALLENGE: &str = "Basic realm=\"Authorization Required\"";

/// Compares two byte strings in a time that does not depend on where they differ.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Checks a password against a bcrypt hash (upstream `bcrypt.compare`). A hash that is not valid
/// never matches.
pub fn check_bcrypt(password: &str, hash: &str) -> bool {
    bcrypt::verify(password, hash).unwrap_or(false)
}

/// The user and the password hash of a `{user, pass}` setting.
#[derive(Debug)]
pub struct BasicAuth {
    user: String,
    pass: String,
    /// SHA-256 of the last password that matched: the hash of a setting cannot change while the
    /// runtime runs, so upstream keeps it to skip the slow bcrypt check.
    cached: Mutex<Option<[u8; 32]>>,
}

impl BasicAuth {
    /// The setting `key` of the `[web]` table: `{user, pass}`, where `pass` is a bcrypt hash, or the
    /// MD5 hex digest of the password when it has 32 characters (the legacy upstream form).
    pub fn from_setting(key: &str, value: &Value) -> crate::Result<Self> {
        let field = |name| value.get(name).and_then(Value::as_str);
        match (field("user"), field("pass")) {
            (Some(user), Some(pass)) => {
                Ok(Self { user: user.to_owned(), pass: pass.to_owned(), cached: Mutex::new(None) })
            }
            _ if value.is_array() => Err(PnexFlowError::NotSupported(format!(
                "`web.{key}`: a list of express middleware functions needs JavaScript"
            ))
            .into()),
            _ => Err(anyhow::Error::from(PnexFlowError::Configuration)
                .context(format!("`web.{key}` must be a table with the strings `user` and `pass`"))),
        }
    }

    /// The setting of `key`, else of `fallback` (upstream `httpNodeAuth || httpAuth`), if any.
    pub fn from_settings(web: &Value, key: &str, fallback: Option<&str>) -> crate::Result<Option<Self>> {
        let found = [Some(key), fallback].into_iter().flatten().find_map(|k| web.get(k).map(|v| (k, v)));
        found.map(|(k, v)| Self::from_setting(k, v)).transpose()
    }

    fn check_password(&self, password: &str) -> bool {
        let digest: [u8; 32] = Sha256::digest(password.as_bytes()).into();
        let mut cached = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if cached.is_some_and(|c| ct_eq(&c, &digest)) {
            return true;
        }
        let ok = if self.pass.len() == 32 {
            let md5 = hex::encode(<md5::Md5 as md5::Digest>::digest(password.as_bytes()));
            ct_eq(md5.as_bytes(), self.pass.as_bytes())
        } else {
            check_bcrypt(password, &self.pass)
        };
        if ok {
            *cached = Some(digest);
        }
        ok
    }

    /// Whether the `Authorization` header holds the user and the password of the setting (the
    /// `basic-auth` package parses it).
    pub fn check(&self, authorization: Option<&str>) -> bool {
        let Some((user, password)) = authorization.and_then(parse_basic) else {
            return false;
        };
        // Check the password even for a wrong user, so the time does not tell the user name.
        let password_ok = self.check_password(&password);
        ct_eq(user.as_bytes(), self.user.as_bytes()) && password_ok
    }
}

/// `Basic <base64 of user:password>`, as the `basic-auth` package reads it.
fn parse_basic(header: &str) -> Option<(String, String)> {
    let header = header.trim_matches(' ');
    let (scheme, credentials) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let credentials = credentials.trim_start_matches(' ');
    let decoded = base64::engine::general_purpose::STANDARD.decode(credentials).ok()?;
    let decoded = String::from_utf8_lossy(&decoded);
    let (user, password) = decoded.split_once(':')?;
    Some((user.to_owned(), password.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // 'password' -> require('bcryptjs').hashSync('password', 8)
    const HASH: &str = "$2a$08$LpYMefvGZ3MjAfZGzcoyR.1BcfHh4wy4NpbN.cEny5aHnWOqjKOXK";

    fn header(user: &str, password: &str) -> String {
        format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}")))
    }

    #[test]
    fn checks_bcrypt_and_md5_passwords() {
        let auth = BasicAuth::from_setting("httpNodeAuth", &json!({"user": "fred", "pass": HASH})).unwrap();
        assert!(auth.check(Some(&header("fred", "password"))));
        assert!(auth.check(Some(&header("fred", "password"))), "cached");
        assert!(!auth.check(Some(&header("fred", "wrong"))));
        assert!(!auth.check(Some(&header("barney", "password"))));
        assert!(!auth.check(None));
        assert!(!auth.check(Some("Bearer abc")));
        // md5('password')
        let md5 = json!({"user": "fred", "pass": "5f4dcc3b5aa765d61d8327deb882cf99"});
        let auth = BasicAuth::from_setting("httpNodeAuth", &md5).unwrap();
        assert!(auth.check(Some(&header("fred", "password"))));
        assert!(!auth.check(Some(&header("fred", "Password"))));
    }

    #[test]
    fn refuses_bad_settings() {
        assert!(BasicAuth::from_setting("httpNodeAuth", &json!([])).is_err());
        assert!(BasicAuth::from_setting("httpNodeAuth", &json!({"user": "fred"})).is_err());
        let web = json!({"httpAuth": {"user": "a", "pass": HASH}});
        assert!(BasicAuth::from_settings(&web, "httpNodeAuth", Some("httpAuth")).unwrap().is_some());
        assert!(BasicAuth::from_settings(&web, "httpStaticAuth", None).unwrap().is_none());
    }
}
