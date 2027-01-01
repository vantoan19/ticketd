//! What an agent must not read: recognized by its name, and found wherever a text shows it.

use std::{borrow::Cow, collections::BTreeSet, ops::Range, sync::OnceLock};

use aho_corasick::{AhoCorasick, AhoCorasickKind};

use crate::page::SHORTEST_SECRET;

/// What stands in for a value the agent must not read.
pub(crate) const HIDDEN: &str = "[hidden]";

/// As many bytes of secrets as ticketd looks for. Of a page with more, nothing is shown.
const MOST: usize = 256 << 10;

/// As often as one text may show them. Only a page that is made for it repeats them more.
const HITS: usize = 100_000;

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

/// Secrets, to be found in any text. A page chooses both and can make them as many and as long as it likes, so
/// a text is read once for all of them.
#[derive(Clone, Default)]
pub(crate) struct Secrets {
    known: BTreeSet<String>,
    /// Made when it is first needed. Nothing in it means that there are too many to look for.
    finder: OnceLock<Option<AhoCorasick>>,
}

impl Secrets {
    pub(crate) fn insert(&mut self, secret: String) {
        if self.known.insert(secret) {
            self.finder = OnceLock::new();
        }
    }

    fn size(&self) -> usize {
        self.known.iter().map(String::len).sum()
    }

    /// Then `hide` leaves nothing of any text.
    pub(crate) fn are_too_many(&self) -> bool {
        self.size() > MOST
    }

    /// Call this before a look adds its own. A page with a new token in each of its forms brings hundreds with
    /// every look, and only those it has now matter.
    pub(crate) fn make_room(&mut self) {
        if self.size() > MOST / 2 {
            *self = Self::default();
        }
    }

    fn finder(&self) -> Option<&AhoCorasick> {
        let made = self.finder.get_or_init(|| {
            if self.are_too_many() {
                return None;
            }
            // An address leaves a code that is in the secret as it is and writes other letters as codes.
            let read = (self.known.iter())
                .filter_map(|secret| String::from_utf8(read_codes(secret, false).0).ok())
                .filter(|read| read.chars().count() >= SHORTEST_SECRET)
                .filter(|read| !self.known.contains(read));
            let all: Vec<String> = (self.known.iter())
                .filter(|secret| !secret.is_empty())
                .cloned()
                .chain(read)
                .collect();
            // The other kinds are faster and take many times the memory.
            (AhoCorasick::builder().kind(Some(AhoCorasickKind::ContiguousNFA)))
                .build(all)
                .ok()
        });
        made.as_ref()
    }

    /// Where a text shows one of them, or a secret part of an address. In their order, and those that overlap
    /// are one.
    pub(crate) fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        let everything = || {
            (!text.is_empty())
                .then_some(0..text.len())
                .into_iter()
                .collect()
        };
        let Some(finder) = self.finder() else {
            return everything();
        };
        let mut found = values_in_addresses(text);
        // As it stands there, and as an address means it, which writes a space also as `+`.
        let mut readings = vec![(Cow::from(text.as_bytes()), Vec::new())];
        for (sign, spaces) in [('%', false), ('+', true)] {
            if text.contains(sign) {
                let (read, codes) = read_codes(text, spaces);
                readings.push((read.into(), codes));
            }
        }
        for (read, codes) in &readings {
            let place = |at: usize| at + 2 * codes.partition_point(|&code| code < at);
            for (count, hit) in finder.find_overlapping_iter(&read[..]).enumerate() {
                if count == HITS {
                    return everything();
                }
                found.push(place(hit.start())..place(hit.end()));
            }
        }
        found.sort_by_key(|range| range.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(found.len());
        for range in found {
            match merged.last_mut() {
                Some(last) if range.start < last.end => last.end = last.end.max(range.end),
                _ => merged.push(range),
            }
        }
        merged
    }

    /// A text without them and without the secret parts of addresses.
    pub(crate) fn hide(&self, text: &str) -> String {
        let mut shown = String::with_capacity(text.len());
        let mut from = 0;
        for hidden in self.ranges(text) {
            shown.push_str(&text[from..hidden.start]);
            shown.push_str(HIDDEN);
            from = hidden.end;
        }
        shown.push_str(&text[from..]);
        shown
    }
}

impl Extend<String> for Secrets {
    fn extend<T: IntoIterator<Item = String>>(&mut self, secrets: T) {
        secrets.into_iter().for_each(|secret| self.insert(secret));
    }
}

/// The bytes that an address means: each percent code is one of them, and with `spaces` a `+` is a space.
/// Also which of them were codes.
fn read_codes(text: &str, spaces: bool) -> (Vec<u8>, Vec<usize>) {
    let digit = |it: u8| char::from(it).to_digit(16);
    let mut read = Vec::with_capacity(text.len());
    let mut codes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let code = match after {
            [high, low, ..] if first == b'%' => digit(*high).zip(digit(*low)),
            _ => None,
        };
        if let Some((high, low)) = code {
            codes.push(read.len());
            read.push((high * 16 + low) as u8);
            rest = &after[2..];
        } else {
            read.push(if spaces && first == b'+' { b' ' } else { first });
            rest = after;
        }
    }
    (read, codes)
}

/// Where the secret values stand in the addresses inside a text, such as after `?token=`.
fn values_in_addresses(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(['?', '&', '#', ';']) {
        let after = &rest[start + 1..];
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
            if end > 0 {
                let at = text.len() - value.len();
                found.push(at..at + end);
            }
            rest = &value[end..];
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets<const N: usize>(known: [&str; N]) -> Secrets {
        let mut secrets = Secrets::default();
        secrets.extend(known.map(str::to_owned));
        secrets
    }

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
            assert_eq!(Secrets::default().hide(text), shown);
        }
    }

    #[test]
    fn a_secret_is_hidden_as_an_address_writes_it_and_the_longest_first() {
        let secrets = secrets(["ab+c/d=", "clé-ü", "test", "test-9f3", "50%41é"]);
        for text in [
            "/reset/ab%2Bc%2Fd%3D",
            "/reset/ab%2bc%2fd%3d",
            "/reset/cl%C3%A9-%C3%BC",
            "/reset/cl%c3%a9-%c3%bc",
            "/reset/test-9f3",
            "/reset/50%41%C3%A9",
            "/reset/50%2541%C3%A9",
        ] {
            assert_eq!(secrets.hide(text), "/reset/[hidden]", "{text}");
        }
    }

    #[test]
    fn a_secret_is_hidden_however_an_address_encodes_it() {
        let known = secrets(["p@ss word", "a%b c"]);
        for text in [
            "/in/p%40ss+word",
            "/in/p%40ss%20word",
            "/in/%70%40ss word",
            "/in/a%25b+c",
            "/in/a%b c",
        ] {
            assert_eq!(known.hide(text), "/in/[hidden]", "{text}");
        }
        assert_eq!(
            known.hide("é%C3%A9 p%40ss+word %zü"),
            "é%C3%A9 [hidden] %zü"
        );
        // Two that overlap leave nothing of either.
        assert_eq!(secrets(["abcd", "cdef"]).hide("x abcdef y"), "x [hidden] y");
    }

    /// Looking for each letter by letter would take hours here, and Stop would wait for it.
    #[test]
    fn a_page_cannot_keep_ticketd_busy_with_what_it_repeats() {
        let letters = "a".repeat(2_000_000);
        let long = format!("{}b", "a".repeat(200_000));
        assert_eq!(secrets([&long]).hide(&letters), letters);
        let shown = secrets([&long]).hide(&format!("{letters}b c"));
        assert_eq!(shown, format!("{}[hidden] c", "a".repeat(1_800_000)));
        assert_eq!(secrets(["aaaa"]).hide(&letters), HIDDEN);
    }

    #[test]
    fn of_more_secrets_than_ticketd_looks_for_nothing_is_shown() {
        let token = |number: usize| format!("{number:0>64}");
        let mut secrets = Secrets::default();
        secrets.extend((0..3000).map(token));
        assert!(!secrets.are_too_many());
        assert_eq!(secrets.hide("Oak"), "Oak");
        secrets.extend((3000..5000).map(token));
        assert!(secrets.are_too_many());
        assert_eq!(
            (secrets.hide("Oak"), secrets.hide("")),
            (HIDDEN.to_owned(), String::new())
        );
        // The next look starts with its own.
        secrets.make_room();
        secrets.extend([token(1)]);
        assert_eq!(secrets.hide(&format!("Oak {}", token(1))), "Oak [hidden]");
    }
}
