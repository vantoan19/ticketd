//! What of a command the next one may read: which kind ran, never its arguments.
//! Arguments and settings can hold secrets, and the brief may go to another provider.

/// How much of one command is shown.
const COMMAND_CHARS: usize = 120;

const RUNNERS: [&str; 20] = [
    "npm test",
    "npm run test",
    "pnpm test",
    "yarn test",
    "bun test",
    "cargo test",
    "cargo nextest",
    "go test",
    "pytest",
    "python -m pytest",
    "vitest",
    "npx vitest",
    "jest",
    "npx jest",
    "dotnet test",
    "make test",
    "mvn test",
    "swift test",
    "rspec",
    "./scripts/check",
];

/// One command of a line, with what separates it from the one before.
struct Part<'a> {
    before: &'a str,
    words: Vec<&'a str>,
}

/// The commands of the first line, without a shell wrapper around them. Separators and
/// blanks inside quotes belong to their word.
fn parts(command: &str) -> Vec<Part<'_>> {
    let mut command = command.trim();
    if let Some((shell, rest)) = command.split_once(" -lc ")
        && shell.ends_with("sh")
    {
        command = rest.trim().trim_matches(['\'', '"']);
    }
    let line = command.lines().next().unwrap_or_default();
    let mut parts = Vec::new();
    let mut part = Part {
        before: "",
        words: Vec::new(),
    };
    let (mut quote, mut escaped, mut start) = (None, false, None);
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' && quote != Some('\'') {
            escaped = true;
            start.get_or_insert(at);
            continue;
        }
        if let Some(open) = quote {
            if c == open {
                quote = None;
            }
            continue;
        }
        // The `&` of `2>&1` and `&>` redirects and separates nothing.
        let redirect =
            c == '&' && (line[..at].ends_with(['>', '<']) || line[at + 1..].starts_with('>'));
        let separator = matches!(c, ';' | '|' | '&') && !redirect;
        if separator || c.is_whitespace() {
            if let Some(start) = start.take() {
                part.words.push(&line[start..at]);
            }
            if separator {
                let doubled = c != ';' && chars.next_if(|(_, next)| *next == c).is_some();
                let next = Part {
                    before: &line[at..at + 1 + usize::from(doubled)],
                    words: Vec::new(),
                };
                parts.push(std::mem::replace(&mut part, next));
            }
            continue;
        }
        if matches!(c, '\'' | '"') {
            quote = Some(c);
        }
        start.get_or_insert(at);
    }
    if let Some(start) = start {
        part.words.push(&line[start..]);
    }
    parts.push(part);
    for part in &mut parts {
        let before_program = part
            .words
            .iter()
            .take_while(|word| {
                word.contains('=') || matches!(**word, "env" | "export" | "sudo" | "time" | "nohup")
            })
            .count();
        part.words.drain(..before_program);
    }
    parts
}

/// The test runner these words start, and whether they say more than its name.
fn runner(words: &[&str]) -> Option<(&'static str, bool)> {
    RUNNERS.into_iter().find_map(|runner| {
        let (count, mut more) = (runner.split(' ').count(), false);
        if words.len() < count {
            return None;
        }
        for (at, (expected, word)) in runner.split(' ').zip(words).enumerate() {
            let rest = word.strip_prefix(expected)?;
            // A script named after the runner's own, as in `test:unit`.
            if !rest.is_empty() && !(at + 1 == count && rest.starts_with(':')) {
                return None;
            }
            more |= !rest.is_empty();
        }
        Some((runner, more || words.len() > count))
    })
}

/// A subcommand or script name, which is not where a secret is written.
fn plain_word(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_lowercase())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || matches!(c, ':' | '-'))
}

fn plain_program(word: &str) -> bool {
    !word.starts_with('-')
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./+-".contains(c))
}

/// What is shown of one part, if it does more than change the folder.
fn shown_part(words: &[&str]) -> Option<String> {
    let program = *words.first()?;
    if program == "cd" {
        return None;
    }
    let (shown, more) = if let Some((runner, more)) = runner(words) {
        (runner.to_owned(), more)
    } else if !plain_program(program) {
        ("…".to_owned(), false)
    } else {
        let mut kept = 1;
        if !matches!(program, "echo" | "printf") && words.get(1).copied().is_some_and(plain_word) {
            kept = 2;
            if words[1] == "run" && words.get(2).copied().is_some_and(plain_word) {
                kept = 3;
            }
        }
        (words[..kept].join(" "), words.len() > kept)
    };
    Some(if more { format!("{shown} …") } else { shown })
}

/// The first line of a command as the brief may say it.
pub(super) fn shown_command(command: &str) -> String {
    let mut line = String::new();
    for part in parts(command) {
        let Some(shown) = shown_part(&part.words) else {
            continue;
        };
        if !line.is_empty() {
            if part.before != ";" {
                line.push(' ');
            }
            line.push_str(part.before);
            line.push(' ');
        }
        line.push_str(&shown);
    }
    if line.is_empty() {
        "…".to_owned()
    } else if line.chars().count() > COMMAND_CHARS {
        format!("{}…", line.chars().take(COMMAND_CHARS).collect::<String>())
    } else {
        line
    }
}

pub(super) fn runs_tests(command: &str) -> bool {
    parts(command)
        .iter()
        .any(|part| runner(&part.words).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_shown_as_its_kind_without_its_arguments_or_settings() {
        for (command, shown) in [
            ("cd api && STRIPE_KEY=sk_live_1 npm test", "npm test"),
            ("OAUTH2_TOKEN=abc npm test", "npm test"),
            ("token=abc pytest tests/pay", "pytest …"),
            (r#"PASS="a b; c" npm test"#, "npm test"),
            (
                r#"curl -H "Authorization: Bearer abc" https://x.test"#,
                "curl …",
            ),
            ("deploy --token abc", "deploy …"),
            ("git push origin main", "git push …"),
            ("npm run deploy -- --key abc", "npm run deploy …"),
            ("echo hunter2 | sudo -S make install", "echo … | …"),
            ("npm test | tee out.log", "npm test | tee …"),
            ("cargo test -p core", "cargo test …"),
            ("/bin/zsh -lc 'cd api && npm test 2>&1'", "npm test …"),
        ] {
            assert_eq!(shown_command(command), shown, "{command}");
        }
    }
}
