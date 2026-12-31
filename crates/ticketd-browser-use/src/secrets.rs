//! What an agent must not read, recognized by its name.

use crate::outline::HIDDEN;

/// Sure signs, wherever they stand in a name.
const PARTS: [&str; 14] = [
    "accesskey",
    "apikey",
    "cardnumber",
    "credential",
    "jwt",
    "onetimecode",
    "passcode",
    "passphrase",
    "passwd",
    "password",
    "privatekey",
    "secret",
    "securitycode",
    "token",
];

/// Too short to look for inside other words.
const WORDS: [&str; 6] = ["csc", "cvc", "cvv", "otp", "pin", "pwd"];

/// These carry a secret in an address, and something harmless on a page, such as a postal code.
const IN_ADDRESSES: [&str; 8] = [
    "auth",
    "code",
    "key",
    "pass",
    "session",
    "sid",
    "sig",
    "signature",
];

/// `apiKey`, `api_key` and `api-key` are the words `api` and `key`.
fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_small = false;
    for letter in name.chars() {
        if !letter.is_alphanumeric() || (letter.is_uppercase() && after_small) {
            words.push(String::new());
        }
        after_small = letter.is_lowercase() || letter.is_numeric();
        if letter.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(letter.to_lowercase());
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

fn is_one_of(words: &[String], short: &[&str]) -> bool {
    let joined = words.concat();
    PARTS.iter().any(|part| joined.contains(part))
        || words.iter().any(|word| short.contains(&word.as_str()))
}

/// Whether a field with this name, id or `autocomplete` holds something secret.
pub(crate) fn names_a_secret(name: &str) -> bool {
    is_one_of(&words(name), &WORDS)
}

/// Hides the secret values in every address inside a text, such as `?token=…`.
pub(crate) fn hide_in_addresses(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(['?', '&', '#', ';']) {
        let (before, after) = rest.split_at(start + 1);
        shown.push_str(before);
        rest = after;
        let Some(equals) = after.find(|c: char| !c.is_alphanumeric() && !"-_.[]%".contains(c))
        else {
            break;
        };
        let (name, value) = after.split_at(equals);
        let Some(value) = value.strip_prefix('=') else {
            continue;
        };
        let words = words(name);
        if is_one_of(&words, &WORDS) || is_one_of(&words, &IN_ADDRESSES) {
            let end = value
                .find(|c: char| c.is_whitespace() || "&#;\"'<>)".contains(c))
                .unwrap_or(value.len());
            shown.push_str(name);
            shown.push('=');
            if end > 0 {
                shown.push_str(HIDDEN);
            }
            rest = &value[end..];
        }
    }
    shown.push_str(rest);
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_recognized_by_its_name_and_a_postal_code_is_none() {
        for name in [
            "password",
            "new-password",
            "userPassword2",
            "one-time-code",
            "api_key",
            "apiKey",
            "cc-csc",
            "CVV",
            "otp",
            "client-secret",
            "csrfToken",
        ] {
            assert!(names_a_secret(name), "{name}");
        }
        for name in [
            "postal-code",
            "footprint",
            "keyboard",
            "spinner",
            "title",
            "",
        ] {
            assert!(!names_a_secret(name), "{name}");
        }
    }

    #[test]
    fn addresses_keep_everything_but_their_secrets() {
        for (text, shown) in [
            (
                "http://localhost:3000/reset?token=abc123&page=2",
                "http://localhost:3000/reset?token=[hidden]&page=2",
            ),
            (
                "/in#access_token=a.b-c&x=1",
                "/in#access_token=[hidden]&x=1",
            ),
            (
                "Open /sign-in?code=99 and wait; then go",
                "Open /sign-in?code=[hidden] and wait; then go",
            ),
            ("/list?page=2&sort=name", "/list?page=2&sort=name"),
            ("/list?token=", "/list?token="),
            (
                "What now? Save & close; done",
                "What now? Save & close; done",
            ),
            ("a?", "a?"),
        ] {
            assert_eq!(hide_in_addresses(text), shown);
        }
    }
}
