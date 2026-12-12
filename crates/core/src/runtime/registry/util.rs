//! Module allow and deny lists: port of `checkModuleAllowed` and `parseModuleList` of upstream
//! `@node-red/registry/lib/util.js`. A rule is `<name>[@<semver range>]`, `*` matches any text.

/// A parsed rule of an allow or deny list.
#[derive(Debug, Clone)]
pub struct ModuleRule {
    module: regex::Regex,
    /// The node-semver range, as written.
    version: Option<String>,
    /// The position of the first `*`, `usize::MAX` for none (upstream `Infinity`).
    wildcard_pos: usize,
}

/// Upstream `parseModuleList`: no list is `["*"]`.
pub fn parse_module_list<S: AsRef<str>>(list: Option<&[S]>) -> Vec<ModuleRule> {
    let parse = |rule: &str| {
        // Upstream `/^(.+?)(?:@(.*))?$/`: the first `@` after the first character.
        let (name, version) = match rule.char_indices().skip(1).find(|(_, c)| *c == '@') {
            Some((i, _)) => (&rule[..i], Some(rule[i + 1..].to_owned())),
            None => (rule, None),
        };
        // Upstream builds the expression without escaping (`.` matches any character). A name that
        // is not a valid expression is matched as text.
        let module = regex::Regex::new(&format!("^{}$", name.replace('*', ".*"))).unwrap_or_else(|_| {
            let escaped = name.split('*').map(regex::escape).collect::<Vec<_>>().join(".*");
            regex::Regex::new(&format!("^{escaped}$")).expect("escaped pattern")
        });
        ModuleRule { module, version, wildcard_pos: name.find('*').unwrap_or(usize::MAX) }
    };
    match list {
        Some(list) => list.iter().map(|r| parse(r.as_ref())).collect(),
        None => vec![parse("*")],
    }
}

/// Upstream `semver.satisfies` for the ranges of a rule: `||` alternatives of comparators. A bare
/// version is an exact match. A version or range that does not parse does not match.
fn satisfies(version: &str, range: &str) -> bool {
    let Ok(version) = semver::Version::parse(version) else { return false };
    range.split("||").any(|alt| {
        let alt = alt.trim();
        let alt = if alt.starts_with(|c: char| c.is_ascii_digit()) { format!("={alt}") } else { alt.to_owned() };
        semver::VersionReq::parse(&alt).is_ok_and(|r| r.matches(&version))
    })
}

fn check_against_list<'a>(module: &str, version: Option<&str>, list: &'a [ModuleRule]) -> Option<&'a ModuleRule> {
    list.iter().find(|rule| {
        rule.module.is_match(module)
            && match (version, &rule.version) {
                (Some(version), Some(range)) => satisfies(version, range),
                _ => true,
            }
    })
}

/// Upstream `checkModuleAllowed`: the most specific matching rule wins (the later first wildcard,
/// then the longer pattern).
pub fn check_module_allowed(module: &str, version: Option<&str>, allow: &[ModuleRule], deny: &[ModuleRule]) -> bool {
    if allow.is_empty() && deny.is_empty() {
        return true;
    }
    match (check_against_list(module, version, allow), check_against_list(module, version, deny)) {
        (Some(_), None) | (None, None) => true,
        (None, Some(_)) => false,
        (Some(a), Some(d)) if a.wildcard_pos != d.wildcard_pos => a.wildcard_pos > d.wildcard_pos,
        // Upstream compares the length of the regular expressions as text (`/^...$/`).
        (Some(a), Some(d)) => a.module.as_str().len() > d.module.as_str().len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_follow_upstream() {
        let check = |m: &str, v: &str, a: &[&str], d: &[&str]| {
            check_module_allowed(m, Some(v), &parse_module_list(Some(a)), &parse_module_list(Some(d)))
        };
        assert!(check("abc", "1.2.3", &["abc"], &["abc@<1.2.3||>1.2.3"]));
        assert!(!check("abc", "1.2.3", &["abc@>=1.2.3"], &["abc"]));
        assert!(check("node-red-contrib-foo", "1.2.3", &["*contrib*"], &["*"]));
    }
}
