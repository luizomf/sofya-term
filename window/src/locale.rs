//! The language that programs speak. An app opened from the Dock starts without one.

use std::{env, path::Path};

use objc2_foundation::NSLocale;

/// Where a Mac keeps those that its programs know.
const KNOWN: &str = "/usr/share/locale";
/// Known to every Mac, and to most of the machines that ssh tells it to.
const FALLBACK: &str = "en_US.UTF-8";

/// What LANG should be, when nobody said.
pub fn missing() -> Option<String> {
    if env::var_os("LANG").is_some_and(|lang| !lang.is_empty()) {
        return None;
    }
    let locale = NSLocale::currentLocale();
    #[expect(deprecated, reason = "what replaces it needs macOS 14")]
    let country = locale.countryCode().map(|country| country.to_string());
    let is_known = |name: &str| Path::new(KNOWN).join(name).is_dir();
    Some(choose(&locale.languageCode().to_string(), country.as_deref(), is_known))
}

/// The user's, as Ghostty does. Someone in Brazil who reads English has an `en_BR`, which no
/// program knows, and with an unknown one they take letters for bytes.
fn choose(language: &str, country: Option<&str>, is_known: impl Fn(&str) -> bool) -> String {
    let own = country.map(|country| format!("{language}_{country}.UTF-8"));
    own.filter(|name| is_known(name)).unwrap_or_else(|| FALLBACK.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_language_that_programs_know_is_given_to_them() {
        let known = |name: &str| ["pt_BR.UTF-8", "en_US.UTF-8"].contains(&name);
        assert_eq!(choose("pt", Some("BR"), known), "pt_BR.UTF-8");
        assert_eq!(choose("en", Some("BR"), known), "en_US.UTF-8");
        assert_eq!(choose("pt", None, known), "en_US.UTF-8");
        assert!(Path::new(KNOWN).join(FALLBACK).is_dir(), "this Mac has it");
    }
}
