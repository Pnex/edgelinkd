// Licensed under the Apache License, Version 2.0

//! Digest access authentication: `buildDigestHeader` of `21-httprequest.js` (RFC 2617/7616).

use md5::Md5;
use sha2::{Digest, Sha256, Sha512};

fn hex<D: Digest>(value: &str) -> String {
    hex::encode(D::digest(value.as_bytes()))
}

/// `digestCompute`. Like upstream, "SHA-512-256" is the first 256 bits of SHA-512, and any other
/// algorithm is MD5.
fn compute(algorithm: Option<&str>, value: &str) -> String {
    let base = algorithm.map(|a| a.to_ascii_lowercase()).unwrap_or_default();
    match base.strip_suffix("-sess").unwrap_or(&base) {
        "sha-256" => hex::<Sha256>(value),
        "sha-512-256" => hex::<Sha512>(value)[..64].to_owned(),
        _ => hex::<Md5>(value),
    }
}

fn challenge(header: &str) -> Vec<(String, String)> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r#"(?i)([a-z0-9_-]+)=(?:"([^"]+)"|([a-z0-9_-]+))"#).expect("regex"));
    re.captures_iter(header)
        .map(|c| (c[1].to_owned(), c.get(2).or(c.get(3)).map(|m| m.as_str().to_owned()).unwrap_or_default()))
        .collect()
}

/// The `Authorization` value for the `WWW-Authenticate` challenge `header`. `user` and `pass`
/// are the JavaScript strings, so a missing one is `"undefined"` as upstream.
pub(super) fn build_header(user: &str, pass: &str, method: &str, path: &str, header: &str) -> Result<String, String> {
    let fields = challenge(header);
    // Later fields win, as in the JavaScript object.
    let get = |name: &str| fields.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    let nonce = get("nonce").ok_or("Invalid digest challenge: missing nonce")?;
    let realm = get("realm").ok_or("Invalid digest challenge: missing realm")?;
    let algorithm = get("algorithm");
    let qop_re = regex::Regex::new(r"(^|,)\s*auth\s*($|,)").expect("regex");
    let qop = qop_re.is_match(get("qop").unwrap_or("undefined")).then_some("auth");
    let nc = qop.map(|_| "00000001");
    let cnonce = qop.map(|_| uuid::Uuid::new_v4().simple().to_string());
    let mut ha1 = compute(algorithm, &format!("{user}:{realm}:{pass}"));
    if algorithm.is_some_and(|a| a.to_ascii_lowercase().ends_with("-sess")) {
        ha1 = compute(algorithm, &format!("{ha1}:{nonce}:{}", cnonce.as_deref().unwrap_or("false")));
    }
    let ha2 = compute(algorithm, &format!("{method}:{path}"));
    let response = match (qop, nc, &cnonce) {
        (Some(qop), Some(nc), Some(cnonce)) => compute(algorithm, &format!("{ha1}:{nonce}:{nc}:{cnonce}:{qop}:{ha2}")),
        _ => compute(algorithm, &format!("{ha1}:{nonce}:{ha2}")),
    };
    let values: [(&str, Option<&str>); 10] = [
        ("username", Some(user)),
        ("realm", Some(realm)),
        ("nonce", Some(nonce)),
        ("uri", Some(path)),
        ("qop", qop),
        ("response", Some(&response)),
        ("nc", nc),
        ("cnonce", cnonce.as_deref()),
        ("algorithm", algorithm),
        ("opaque", get("opaque")),
    ];
    let parts: Vec<String> = values
        .iter()
        .filter_map(|(k, v)| v.filter(|v| !v.is_empty()).map(|v| (k, v)))
        .map(
            |(k, v)| if matches!(*k, "qop" | "nc" | "algorithm") { format!("{k}={v}") } else { format!("{k}=\"{v}\"") },
        )
        .collect();
    Ok(format!("Digest {}", parts.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_without_qop_is_rfc_2617() {
        // RFC 2617 §3.5 example, without qop.
        let header = build_header(
            "Mufasa",
            "Circle Of Life",
            "GET",
            "/dir/index.html",
            r#"Digest realm="testrealm@host.com", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093""#,
        )
        .unwrap();
        let ha1 = hex::<Md5>("Mufasa:testrealm@host.com:Circle Of Life");
        let ha2 = hex::<Md5>("GET:/dir/index.html");
        let expected = hex::<Md5>(&format!("{ha1}:dcd98b7102dd2f0e8b11d0f600bfb0c093:{ha2}"));
        assert!(header.contains(&format!("response=\"{expected}\"")), "{header}");
        assert!(header.starts_with("Digest username=\"Mufasa\", realm=\"testrealm@host.com\""));
    }

    #[test]
    fn missing_nonce_is_an_error() {
        assert_eq!(
            build_header("u", "p", "GET", "/", r#"Digest realm="r""#).unwrap_err(),
            "Invalid digest challenge: missing nonce"
        );
    }
}
