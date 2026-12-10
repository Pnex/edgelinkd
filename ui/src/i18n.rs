//! UI i18n with Fluent (`dioxus-i18n`), same model as pnex-rust: every
//! visible text goes through `t!("key")`, and the two locales keep the same
//! keys (checked by the test below).

use dioxus_i18n::prelude::*;
use dioxus_i18n::unic_langid::{LanguageIdentifier, langid};

const EN: &str = include_str!("../locales/en-US.ftl");
const FR: &str = include_str!("../locales/fr-FR.ftl");

/// Installs the i18n provider. Call once, at the root of the app.
pub fn init() -> I18n {
    use_init_i18n(|| {
        I18nConfig::new(initial_locale())
            .with_locale((langid!("en-US"), EN))
            .with_locale((langid!("fr-FR"), FR))
            .with_fallback(langid!("en-US"))
    })
}

/// Browser language on web, else en-US.
fn initial_locale() -> LanguageIdentifier {
    #[cfg(target_arch = "wasm32")]
    if let Some(tag) = web_sys::window().and_then(|w| w.navigator().language()).as_deref().and_then(locale_from_tag) {
        return tag;
    }
    langid!("en-US")
}

/// Maps "fr", "fr-FR", "fr-BE", "en-GB"… to a supported locale by its language subtag.
pub fn locale_from_tag(tag: &str) -> Option<LanguageIdentifier> {
    match tag.split(['-', '_']).next()?.to_ascii_lowercase().as_str() {
        "fr" => Some(langid!("fr-FR")),
        "en" => Some(langid!("en-US")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn keys(ftl: &str) -> BTreeSet<&str> {
        ftl.lines()
            .filter(|l| l.chars().next().is_some_and(|c| c.is_ascii_lowercase()))
            .filter_map(|l| l.split_once(" =").map(|(k, _)| k))
            .collect()
    }

    #[test]
    fn locales_have_the_same_keys() {
        assert_eq!(keys(EN), keys(FR));
        assert!(!keys(EN).is_empty());
    }

    #[test]
    fn maps_language_tags() {
        assert_eq!(locale_from_tag("fr-BE"), Some(langid!("fr-FR")));
        assert_eq!(locale_from_tag("en_GB"), Some(langid!("en-US")));
        assert_eq!(locale_from_tag("de"), None);
    }
}
