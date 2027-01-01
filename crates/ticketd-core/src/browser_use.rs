//! What an agent can ask of its own browser. The command, the app channel and the desktop share it.
//! Answers are text for the agent, so only the questions need a shape here.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::app_channel::AppCommand;
use crate::{ChatInteraction, ChatInteractionKind};

pub const PART: &str = "browser";

/// The Harnesses in which a release offers the browser: the agent apps that passed the trials with
/// it (T-AX815). Empty, because those trials have not been run.
const PASSED: &[&str] = &[];

/// Whether agents of this Harness get the browser. A development build offers it in every one, so
/// that they can be tried. A Personal Agent counts by the Harness it runs with.
pub fn offered_in(harness: &str, release: bool) -> bool {
    !release || PASSED.contains(&harness)
}

/// Refuses a picture that an agent's browser took as the source of a File. Only the question in the Chat
/// makes one of it. Every way in that takes a path asks this, because each of them is one that an agent
/// can use. A signpost, not a wall: an agent that copies the picture elsewhere passes.
pub fn refuse_picture(path: &std::path::Path) -> Result<(), crate::Error> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let parts: Vec<_> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    let taken = parts
        .windows(2)
        .any(|pair| pair[0] == "agent-browsers" && pair[1].starts_with("job-"));
    if taken {
        return Err(crate::Error::Attachment(
            "This is a picture of an agent's browser. Use `ticketd browser keep`, which asks the person.".into(),
        ));
    }
    Ok(())
}

/// Goes up whenever a request changes its meaning. The app refuses any other version before it acts.
pub const VERSION: u32 = 1;

/// Seconds that `wait` waits when the agent names none, and the most it may name.
pub const WAIT_SECONDS: u8 = 3;
pub const LONGEST_WAIT_SECONDS: u8 = 15;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum BrowserAction {
    /// What Browser Use can do here, without starting anything.
    Status,
    /// Open a page of an allowed site in a fresh browser, or go there in the one that is open.
    Open {
        address: String,
        /// What the agent wants to check. The person reads it above the page.
        purpose: String,
        /// The one record a save may change. Without it the job only reads.
        record: Option<String>,
        /// Leave a page that asks whether to lose unsaved input.
        confirm: bool,
    },
    /// Look at the page again, or at one part of it, or only at the lines with some words.
    Snapshot {
        part: Option<Reference>,
        find: Option<String>,
    },
    /// Wait for a text. Only reads.
    Wait {
        expect: Option<String>,
        seconds: u8,
    },
    /// Do one thing to a control from the latest look.
    Act {
        step: Step,
        /// A text that shows the step worked.
        expect: Option<String>,
        /// Answer yes when the page asks "are you sure?". Otherwise ticketd answers no.
        confirm: bool,
    },
    Screenshot {
        part: Option<Reference>,
        /// 1 is the page as it is tested, 2 shows small details. There is no other.
        #[serde(default = "as_tested")]
        scale: u8,
    },
    /// Ask the person to keep pictures that this browser took as Files.
    Keep {
        pictures: Vec<u32>,
        on: KeepOn,
        name: Option<String>,
    },
    /// The answer to an earlier request that took too long.
    Result {
        id: Uuid,
    },
    Close,
}

/// Where kept pictures go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepOn {
    /// A Ticket's reference or ID.
    Ticket(String),
    /// A Plan's ID.
    Plan(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    Click {
        on: Reference,
    },
    Fill {
        on: Reference,
        text: String,
    },
    Select {
        on: Reference,
        option: String,
    },
    Press {
        key: String,
    },
    /// Bring a control into view, or move by one screen.
    Scroll {
        to: ScrollTo,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollTo {
    Up,
    Down,
    Control(Reference),
}

fn as_tested() -> u8 {
    1
}

/// A control as the latest look named it, written `e12`. Some agents know `@e12` from other tools, so
/// that is read too, but never written: PowerShell drops a bare word that starts with `@`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Reference(u32);

impl Reference {
    pub fn new(number: u32) -> Self {
        Self(number)
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "e{}", self.0)
    }
}

impl From<Reference> for String {
    fn from(reference: Reference) -> Self {
        reference.to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAReference;

impl fmt::Display for NotAReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a control is written like e3, as the latest look names it")
    }
}

impl std::error::Error for NotAReference {}

impl FromStr for Reference {
    type Err = NotAReference;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let digits = text
            .strip_prefix('@')
            .unwrap_or(text)
            .strip_prefix('e')
            .ok_or(NotAReference)?;
        // `parse` would also take a plus sign.
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(NotAReference);
        }
        digits.parse().map(Self).map_err(|_| NotAReference)
    }
}

impl TryFrom<String> for Reference {
    type Error = NotAReference;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

#[derive(Serialize)]
struct Outgoing<'a> {
    version: u32,
    action: &'a BrowserAction,
}

/// Read before the action, because another version may word its actions differently.
#[derive(Deserialize)]
struct Version {
    version: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Incoming {
    #[serde(rename = "version")]
    _version: u32,
    action: BrowserAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    OtherVersion,
    Invalid,
}

impl BrowserAction {
    pub fn command(&self) -> Result<AppCommand, serde_json::Error> {
        let words = serde_json::to_string(&Outgoing {
            version: VERSION,
            action: self,
        })?;
        Ok(AppCommand::new(PART, vec![words]))
    }

    pub fn from_command(command: &AppCommand) -> Result<Self, Unreadable> {
        let [words] = command.words.as_slice() else {
            return Err(Unreadable::Invalid);
        };
        match serde_json::from_str(words) {
            Ok(Version { version: VERSION }) => {}
            Ok(Version { .. }) => return Err(Unreadable::OtherVersion),
            Err(_) => return Err(Unreadable::Invalid),
        }
        serde_json::from_str(words)
            .map(|Incoming { action, .. }| action)
            .map_err(|_| Unreadable::Invalid)
    }
}

/// The agent's words above a question are one line this long at most.
const LONGEST_PURPOSE: usize = 300;

const SITE_QUESTION: &str = "browser-site:";

/// Whether an agent may use a site in its browser, as the Chat asks the person.
///
/// It is stored as a plain approval with this as its reason, so that an older ticketd can still
/// read the Chat, and it is recognised by its ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteQuestion {
    pub asker: String,
    /// Such as `http://localhost:5173`.
    pub origin: String,
    /// What the agent says it checks.
    pub purpose: String,
}

impl SiteQuestion {
    pub fn new(asker: String, origin: String, purpose: &str) -> Self {
        // The agent writes this: no line breaks, and nothing that reorders or hides letters.
        let shown: String = purpose
            .chars()
            .filter(|&letter| {
                !matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
            })
            .map(|letter| if letter.is_control() { ' ' } else { letter })
            .collect();
        let words = shown.split_whitespace().collect::<Vec<_>>().join(" ");
        Self {
            asker,
            origin,
            purpose: words.chars().take(LONGEST_PURPOSE).collect(),
        }
    }

    /// Host and port, as the person reads the site.
    pub fn site(&self) -> &str {
        self.origin.trim_start_matches("http://")
    }

    pub fn interaction_id(request: Uuid) -> String {
        format!("{SITE_QUESTION}{request}")
    }

    pub fn stored(interaction: &ChatInteraction) -> Option<Self> {
        if interaction.kind != ChatInteractionKind::Approval
            || !interaction.id.starts_with(SITE_QUESTION)
        {
            return None;
        }
        serde_json::from_str(interaction.reason.as_deref()?).ok()
    }
}

const KEEP_QUESTION: &str = "browser-keep:";

/// Whether pictures of an agent's browser may become Files, as the Chat asks the person. Stored like
/// a [`SiteQuestion`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeepQuestion {
    pub asker: String,
    /// Such as `http://localhost:5173`.
    pub origin: String,
    pub pictures: usize,
    /// The Ticket or Plan in the person's words, such as `T-12 Fix the title`.
    pub record: String,
}

impl KeepQuestion {
    /// Such as `2 pictures of localhost:5173`.
    pub fn what(&self) -> String {
        let pictures = if self.pictures == 1 {
            "picture"
        } else {
            "pictures"
        };
        let site = self.origin.trim_start_matches("http://");
        format!("{} {pictures} of {site}", self.pictures)
    }

    pub fn interaction_id(request: Uuid) -> String {
        format!("{KEEP_QUESTION}{request}")
    }

    /// The question and the ID of its request.
    pub fn stored(interaction: &ChatInteraction) -> Option<(Uuid, Self)> {
        if interaction.kind != ChatInteractionKind::Approval {
            return None;
        }
        let request = interaction.id.strip_prefix(KEEP_QUESTION)?.parse().ok()?;
        let question = serde_json::from_str(interaction.reason.as_deref()?).ok()?;
        Some((request, question))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(words: &str) -> AppCommand {
        AppCommand::new(PART, vec![words.to_owned()])
    }

    #[test]
    fn a_request_arrives_as_it_was_sent() {
        let action = BrowserAction::Act {
            step: Step::Fill {
                on: Reference::new(3),
                text: "Cedar".to_owned(),
            },
            expect: Some("Saved".to_owned()),
            confirm: false,
        };
        let sent = action.command().unwrap();
        assert_eq!(
            sent.words,
            [
                r#"{"version":1,"action":{"do":"act","step":{"step":"fill","on":"e3","text":"Cedar"},"expect":"Saved","confirm":false}}"#
            ]
        );
        assert_eq!(BrowserAction::from_command(&sent), Ok(action));
    }

    #[test]
    fn another_version_is_named_even_when_its_words_are_unknown() {
        let later = command(r#"{"version":2,"action":{"do":"fly"},"speed":"fast"}"#);
        assert_eq!(
            BrowserAction::from_command(&later),
            Err(Unreadable::OtherVersion)
        );
        for invalid in [
            r#"{"version":1,"action":{"do":"fly"}}"#,
            r#"{"version":1,"action":{"do":"wait","seconds":3,"also":"this"}}"#,
            r#"{"version":1,"action":{"do":"close"},"speed":"fast"}"#,
            r#"{"action":{"do":"close"}}"#,
            "close",
        ] {
            assert_eq!(
                BrowserAction::from_command(&command(invalid)),
                Err(Unreadable::Invalid),
                "{invalid}"
            );
        }
    }

    #[test]
    fn the_agents_words_above_a_question_are_one_short_line() {
        let question = SiteQuestion::new(
            "Codex".to_owned(),
            "http://localhost:5173".to_owned(),
            &format!("  Check\r\nthe\u{202e} save\t{}", "x".repeat(400)),
        );
        assert!(question.purpose.starts_with("Check the save x"));
        assert_eq!(question.purpose.chars().count(), LONGEST_PURPOSE);
        assert_eq!(question.site(), "localhost:5173");
    }

    #[test]
    fn a_release_offers_the_browser_only_to_agent_apps_that_passed() {
        for harness in ["claude_code", "codex", "antigravity"] {
            assert!(offered_in(harness, false), "{harness}");
            assert_eq!(offered_in(harness, true), PASSED.contains(&harness));
        }
    }

    #[test]
    fn a_control_is_written_one_way() {
        assert_eq!(Reference::new(12).to_string(), "e12");
        for known in ["e12", "@e12"] {
            assert_eq!(known.parse(), Ok(Reference::new(12)));
        }
        for other in ["12", "e", "e+1", "e-1", "e1 ", "E1", "@@e1", "e99999999999"] {
            assert_eq!(other.parse::<Reference>(), Err(NotAReference), "{other}");
        }
    }
}
