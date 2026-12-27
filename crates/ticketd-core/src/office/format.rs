//! A number as its cell's number format shows it: decimals, grouping, currency, percent
//! and dates. A format this does not know shows the number as it is stored.

use chrono::{Datelike, Duration, NaiveDate, Timelike};

/// The format code of a built-in format ID, for the IDs a file does not spell out.
pub(super) fn builtin(id: u32) -> &'static str {
    match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 | 6 => "$#,##0;($#,##0)",
        7 | 8 => "$#,##0.00;($#,##0.00)",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        14 => "m/d/yyyy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yyyy h:mm",
        37 | 38 => "#,##0;(#,##0)",
        39 | 40 => "#,##0.00;(#,##0.00)",
        45 => "mm:ss",
        46 => "h:mm:ss",
        47 => "mm:ss",
        48 => "0.0E+00",
        _ => "General",
    }
}

/// One token of a format section.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// Text shown as it is: quoted, escaped or a currency sign.
    Literal(String),
    /// `0`, `#` or `?`.
    Digit(char),
    Point,
    Comma,
    Percent,
    Exponent,
    /// A run of one date or time letter.
    Date(char, usize),
    /// `[h]`, `[mm]` or `[s]`: all the hours, minutes or seconds, past a day.
    Elapsed(char, usize),
    AmPm,
    At,
}

fn tokens(section: &str) -> Vec<Token> {
    let characters: Vec<char> = section.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        index += 1;
        match character {
            '"' => {
                let mut literal = String::new();
                while index < characters.len() && characters[index] != '"' {
                    literal.push(characters[index]);
                    index += 1;
                }
                index += 1;
                tokens.push(Token::Literal(literal));
            }
            '\\' => {
                if let Some(next) = characters.get(index) {
                    tokens.push(Token::Literal(next.to_string()));
                    index += 1;
                }
            }
            // `_x` leaves the width of x, `*x` repeats x: neither is text.
            '_' | '*' => index += 1,
            '[' => {
                let mut inside = String::new();
                while index < characters.len() && characters[index] != ']' {
                    inside.push(characters[index]);
                    index += 1;
                }
                index += 1;
                // `[$€-407]` names a currency sign; colors and conditions are not text.
                if let Some(rest) = inside.strip_prefix('$') {
                    let sign = rest.split('-').next().unwrap_or_default();
                    tokens.push(Token::Literal(sign.to_owned()));
                } else if let Some(first) = inside.to_ascii_lowercase().chars().next()
                    && matches!(first, 'h' | 'm' | 's')
                    && inside.chars().all(|c| c.eq_ignore_ascii_case(&first))
                {
                    tokens.push(Token::Elapsed(first, inside.len()));
                }
            }
            '0' | '#' | '?' => tokens.push(Token::Digit(character)),
            '.' => tokens.push(Token::Point),
            ',' => tokens.push(Token::Comma),
            '%' => tokens.push(Token::Percent),
            '@' => tokens.push(Token::At),
            'E' | 'e' if matches!(characters.get(index), Some('+' | '-')) => {
                index += 1;
                tokens.push(Token::Exponent);
            }
            'A' | 'a' => {
                let rest: String = characters[index - 1..].iter().take(5).collect();
                if rest.eq_ignore_ascii_case("am/pm") {
                    index += 4;
                    tokens.push(Token::AmPm);
                } else if rest.to_ascii_lowercase().starts_with("a/p") {
                    index += 2;
                    tokens.push(Token::AmPm);
                } else {
                    tokens.push(Token::Literal(character.to_string()));
                }
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let letter = character.to_ascii_lowercase();
                let mut length = 1;
                while characters
                    .get(index)
                    .is_some_and(|next| next.to_ascii_lowercase() == letter)
                {
                    index += 1;
                    length += 1;
                }
                tokens.push(Token::Date(letter, length));
            }
            other => tokens.push(Token::Literal(other.to_string())),
        }
    }
    tokens
}

/// Split at the `;` that is not inside quotes or brackets.
fn sections(code: &str) -> Vec<&str> {
    let mut sections = Vec::new();
    let (mut start, mut quoted, mut bracket, mut escaped) = (0, false, false, false);
    for (index, character) in code.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            ';' if !quoted && !bracket => {
                sections.push(&code[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    sections.push(&code[start..]);
    sections
}

/// The longest code a spreadsheet application writes.
const LONGEST_CODE: usize = 255;

/// The text of a section that says General, with what stands around it.
fn general_section(section: &str, value: f64) -> Option<String> {
    let at = section.to_ascii_lowercase().find("general")?;
    let before = &section[..at];
    if before.matches('"').count() % 2 == 1 {
        return None;
    }
    let text = |part: &str| -> String {
        tokens(part)
            .iter()
            .filter_map(|token| match token {
                Token::Literal(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    };
    let after = &section[at + "general".len()..];
    Some(format!("{}{}{}", text(before), general(value), text(after)))
}

/// What the cell shows for `value`. `date1904` is the workbook's date system.
pub(super) fn apply(code: &str, value: f64, date1904: bool) -> String {
    if code.len() > LONGEST_CODE || code.is_empty() || code.eq_ignore_ascii_case("general") {
        return general(value);
    }
    let sections = sections(code);
    let (section, signed) = match sections.as_slice() {
        [_, negative, ..] if value < 0.0 => (*negative, false),
        [_, _, zero, ..] if value == 0.0 => (*zero, false),
        [first, ..] => (*first, value < 0.0),
        [] => return general(value),
    };
    // The first section shows the sign itself; a section for negatives writes its own.
    let number_shown = if signed { value } else { value.abs() };
    if let Some(shown) = general_section(section, number_shown) {
        return shown;
    }
    let tokens = tokens(section);
    if tokens
        .iter()
        .any(|t| matches!(t, Token::Date(..) | Token::Elapsed(..)))
    {
        return date(&tokens, value, date1904).unwrap_or_else(|| general(value));
    }
    if tokens.contains(&Token::At) || tokens.contains(&Token::Exponent) {
        return general(value);
    }
    number(&tokens, value.abs(), signed).unwrap_or_else(|| general(value))
}

/// Up to eleven significant digits, as General shows them.
pub(super) fn general(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let magnitude = value.abs();
    if !(1e-9..1e11).contains(&magnitude) {
        return format!("{value:E}");
    }
    let whole = magnitude.log10().floor() as i32 + 1;
    let decimals = (11 - whole.max(1)).max(0) as usize;
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

fn number(tokens: &[Token], mut value: f64, negative: bool) -> Option<String> {
    let digits = |token: &&Token| matches!(token, Token::Digit(_));
    let first = tokens.iter().position(|t| matches!(t, Token::Digit(_)));
    let Some(first) = first else {
        // A section of text only, such as "-" for zero.
        return Some(
            tokens
                .iter()
                .filter_map(|t| match t {
                    Token::Literal(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect(),
        );
    };
    let last = tokens.iter().rposition(|t| digits(&t))?;
    let point = tokens.iter().position(|t| *t == Token::Point);
    let decimals = point.map_or(0, |point| tokens[point..].iter().filter(digits).count());
    let required = point.map_or(0, |point| {
        tokens[point..]
            .iter()
            .filter(|t| **t == Token::Digit('0'))
            .count()
    });
    let integer_end = point.unwrap_or(last + 1);
    let minimum = tokens[..integer_end]
        .iter()
        .filter(|t| **t == Token::Digit('0'))
        .count();
    let grouped = tokens[first..integer_end.max(first)].contains(&Token::Comma);
    // Text among the digits, as in a phone number, is placed; a fraction is not known here.
    let parted = tokens[first..=last]
        .iter()
        .any(|t| matches!(t, Token::Literal(_)));
    if parted && (point.is_some() || grouped || tokens.contains(&Token::Digit('?'))) {
        return None;
    }
    // Commas right after the last digit divide by a thousand each.
    let scale = tokens[last + 1..]
        .iter()
        .take_while(|t| **t == Token::Comma)
        .count();
    value /= 1000_f64.powi(scale as i32);
    if tokens.contains(&Token::Percent) {
        value *= 100.0;
    }
    if decimals > 20 || value >= 1e18 {
        return None;
    }
    let text = format!("{value:.decimals$}");
    let (integer, fraction) = text.split_once('.').unwrap_or((text.as_str(), ""));
    let mut integer = if integer == "0" && minimum == 0 {
        String::new()
    } else {
        format!("{integer:0>minimum$}")
    };
    if grouped {
        let length = integer.len();
        integer = integer
            .chars()
            .enumerate()
            .flat_map(|(i, c)| {
                (i > 0 && (length - i) % 3 == 0)
                    .then_some(',')
                    .into_iter()
                    .chain(Some(c))
            })
            .collect();
    }
    let mut fraction = fraction.to_owned();
    while fraction.len() > required && fraction.ends_with('0') {
        fraction.pop();
    }
    let body = if fraction.is_empty() {
        integer
    } else {
        format!("{integer}.{fraction}")
    };
    let mut shown = String::new();
    if negative && text.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
        shown.push('-');
    }
    if parted {
        // Each place takes its digit from the right; the first takes what is left over.
        let places = tokens.iter().filter(digits).count();
        let mut rest = body.as_str();
        let mut place = places;
        for token in tokens {
            match token {
                Token::Literal(text) => shown.push_str(text),
                Token::Percent => shown.push('%'),
                Token::Digit(_) => {
                    place -= 1;
                    let (now, later) = rest.split_at(rest.len().saturating_sub(place));
                    shown.push_str(now);
                    rest = later;
                }
                _ => {}
            }
        }
        return Some(shown);
    }
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Literal(text) => shown.push_str(text),
            Token::Percent => shown.push('%'),
            _ if index == first => shown.push_str(&body),
            _ => {}
        }
    }
    Some(shown)
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn date(tokens: &[Token], value: f64, date1904: bool) -> Option<String> {
    if !(0.0..2_958_466.0).contains(&value) {
        return None;
    }
    let base = if date1904 {
        NaiveDate::from_ymd_opt(1904, 1, 1)?
    } else if value < 60.0 {
        // The 1900 system counts a 29 February 1900 that did not happen.
        NaiveDate::from_ymd_opt(1899, 12, 31)?
    } else {
        NaiveDate::from_ymd_opt(1899, 12, 30)?
    };
    let seconds = (value * 86_400.0).round() as i64;
    let at = base
        .and_hms_opt(0, 0, 0)?
        .checked_add_signed(Duration::seconds(seconds))?;
    let twelve = tokens.contains(&Token::AmPm);
    let mut shown = String::new();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Literal(text) => shown.push_str(text),
            Token::Point => shown.push('.'),
            Token::Comma => shown.push(','),
            Token::Elapsed(unit, length) => {
                let total = match unit {
                    'h' => seconds / 3600,
                    'm' => seconds / 60,
                    _ => seconds,
                };
                shown.push_str(&format!("{total:0>length$}"));
            }
            Token::AmPm => shown.push_str(if at.hour() < 12 { "AM" } else { "PM" }),
            Token::Date(letter, length) => {
                let month = MONTHS[at.month0() as usize];
                let day = DAYS[at.weekday().num_days_from_monday() as usize];
                let pad = |n: u32| {
                    if *length > 1 {
                        format!("{n:02}")
                    } else {
                        n.to_string()
                    }
                };
                // `m` means minutes beside hours or seconds, and months otherwise.
                let minutes = *letter == 'm'
                    && *length <= 2
                    && (tokens[..index]
                        .iter()
                        .rev()
                        .find_map(|t| match t {
                            Token::Date(c, _) | Token::Elapsed(c, _) => Some(*c == 'h'),
                            _ => None,
                        })
                        .unwrap_or(false)
                        || tokens[index + 1..]
                            .iter()
                            .find_map(|t| match t {
                                Token::Date(c, _) => Some(*c == 's'),
                                _ => None,
                            })
                            .unwrap_or(false));
                shown.push_str(&match (letter, length) {
                    ('y', 1 | 2) => format!("{:02}", at.year() % 100),
                    ('y', _) => at.year().to_string(),
                    ('m', _) if minutes => pad(at.minute()),
                    ('m', 1 | 2) => pad(at.month()),
                    ('m', 3) => month[..3].to_owned(),
                    ('m', 5) => month[..1].to_owned(),
                    ('m', _) => month.to_owned(),
                    ('d', 1 | 2) => pad(at.day()),
                    ('d', 3) => day[..3].to_owned(),
                    ('d', _) => day.to_owned(),
                    ('h', _) if twelve => pad((at.hour() + 11) % 12 + 1),
                    ('h', _) => pad(at.hour()),
                    _ => pad(at.second()),
                });
            }
            _ => {}
        }
    }
    Some(shown)
}

#[cfg(test)]
mod tests {
    use super::apply;

    #[test]
    fn a_number_reads_as_its_format_shows_it() {
        for (code, value, shown) in [
            ("General", 18.0, "18"),
            ("General", 0.1 + 0.2, "0.3"),
            ("\"$\"#,##0", 1536.0, "$1,536"),
            ("[$€-407]#,##0.00", 4.5, "€4.50"),
            ("#,##0;(#,##0)", -1200.0, "(1,200)"),
            ("0.0%", 0.256, "25.6%"),
            ("#,##0,\"k\"", 12_400.0, "12k"),
            ("yyyy-mm-dd", 45_292.0, "2024-01-01"),
            ("d mmm yyyy h:mm", 45_292.5, "1 Jan 2024 12:00"),
            ("h:mm AM/PM", 0.75, "6:00 PM"),
            ("[h]:mm", 1.5, "36:00"),
            ("[mm]:ss", 0.0625, "90:00"),
            ("General;-General", -2.5, "-2.5"),
            ("General\" kg\"", 3.0, "3 kg"),
            ("# ?/?", 1.5, "1.5"),
            ("000-00-0000", 123_456_789.0, "123-45-6789"),
            ("(000) 000-0000", 15_551_234_567.0, "(1555) 123-4567"),
        ] {
            assert_eq!(apply(code, value, false), shown, "{code} {value}");
        }
    }

    #[test]
    fn a_code_no_application_writes_shows_the_stored_number() {
        assert_eq!(apply(&"0".repeat(70_000), 5.0, false), "5");
    }
}
