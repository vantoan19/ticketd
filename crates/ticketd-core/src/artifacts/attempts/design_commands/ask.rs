//! `design ask`: one question about a screen or a part, from the lead of a turn, once its
//! work is saved. The turn does not wait for the answer.

use super::DesignCommandTarget;
use super::*;
use crate::DesignDestination;
use crate::design_questions;
use crate::discussions::REGION_SCALE;

/// Where a question about a whole screen stands: by its top right corner.
const SCREEN_PIN: [u32; 2] = [REGION_SCALE * 19 / 20, REGION_SCALE / 20];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignAsked {
    pub artifact_id: String,
    /// The Discussion that holds the question.
    pub comment: String,
    pub screen: Option<String>,
    /// What the Agent should know: a part that was not found, and what happens next.
    pub note: String,
}

/// The one place on a screen that has a part's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignPartFound {
    pub selector: String,
    pub words: String,
    pub control: bool,
    /// x, y, width and height, in [`REGION_SCALE`] parts of the screen.
    pub place: [u32; 4],
}

/// The page to read to find a part of a screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignPartPage {
    pub artifact_id: String,
    pub version_id: String,
    pub destination: DesignDestination,
    pub width: u32,
    pub height: u32,
}

/// One part of a page as `anchor.js` names it. The page's own words, so nothing in it is
/// to be trusted.
#[derive(Deserialize)]
struct Part {
    selector: String,
    #[serde(default)]
    words: String,
    name: Option<String>,
    #[serde(default)]
    control: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Words as they are compared: no case, quotes or double spaces.
fn plain(words: &str) -> String {
    words
        .replace(['“', '”', '"'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The one part of a page that `named` means, out of the list the page gave of its parts
/// while it was drawn at `viewport`. "Pay button" also names a button that says more than
/// "Pay". None where no part or more than one has the words.
pub fn design_part(report: &str, named: &str, viewport: (u32, u32)) -> Option<DesignPartFound> {
    let parts: Vec<Part> = serde_json::from_str(report).ok()?;
    let named = plain(named);
    let (short, button) = match named.strip_suffix(" button") {
        Some(short) => (short, true),
        None => (named.as_str(), false),
    };
    if short.is_empty() {
        return None;
    }
    let exact: Vec<&Part> = parts
        .iter()
        .filter(|part| {
            plain(&part.words) == named || part.name.as_deref().map(plain).as_ref() == Some(&named)
        })
        .collect();
    let found = if exact.is_empty() {
        parts
            .iter()
            .filter(|part| (part.control || !button) && plain(&part.words).contains(short))
            .collect()
    } else {
        exact
    };
    let [part] = found[..] else {
        return None;
    };
    let of = |value: f64, whole: u32| {
        let parts = value / f64::from(whole.max(1)) * f64::from(REGION_SCALE);
        parts.clamp(0.0, f64::from(REGION_SCALE)).round() as u32
    };
    let (x, y) = (of(part.x, viewport.0), of(part.y, viewport.1));
    Some(DesignPartFound {
        selector: part.selector.clone(),
        words: part.words.clone(),
        control: part.control,
        place: [
            x,
            y,
            of(part.width, viewport.0).min(REGION_SCALE - x),
            of(part.height, viewport.1).min(REGION_SCALE - y),
        ],
    })
}

impl Workspace {
    /// The saved page on which `screen` of a Design is drawn now; none where there is no
    /// such screen.
    pub fn design_part_page(
        &self,
        design: &str,
        screen: &str,
    ) -> Result<Option<DesignPartPage>, Error> {
        let artifact = self.artifact(design_id(design), None)?;
        let found = self
            .base_design(Some(&artifact.version))?
            .screens
            .into_iter()
            .find(|known| known.id == screen);
        Ok(found.map(|found| DesignPartPage {
            artifact_id: artifact.id,
            version_id: artifact.current_version_id,
            destination: found.destination,
            width: found.width,
            height: found.height,
        }))
    }

    /// Ask the person a question. `part` is where the desktop found the part that the
    /// command names, on the saved page of its screen.
    pub fn design_ask(
        &mut self,
        command: DesignCommand,
        part: Option<DesignPartFound>,
        caller: &AppCaller,
        scratchpad: &Path,
        check: &dyn Fn() -> Result<(), Error>,
    ) -> Result<DesignAsked, Error> {
        let DesignCommand::Ask {
            design,
            question,
            screen,
            part: named,
            answers,
            request_id,
        } = command
        else {
            return Err(invalid("not a question about a Design"));
        };
        let artifact_id = design_id(&design).to_owned();
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        check()?;
        let body = design_questions::written(&question, &answers)?;
        if named.is_some() && screen.is_none() {
            return Err(invalid("name the screen of that part with --screen"));
        }
        let input = serde_json::to_string(&(
            "design_ask",
            &caller.chat_id,
            &artifact_id,
            &body,
            &screen,
            &named,
        ))?;
        if let Some(known) = write_scope::replay_outcome(&self.connection, &request_id, &input)? {
            return Ok(known);
        }
        self.may_ask(&artifact_id, caller)?;
        self.saved_before_asking(&artifact_id, caller, scratchpad)?;
        let name = self.writer_name(caller)?;
        let sent_to = caller
            .participant_id
            .as_deref()
            .map(|participant| ParticipantKey::parse(participant).agent_id.to_owned());

        let artifact = self.artifact(&artifact_id, None)?;
        let version = artifact.current_version_id.clone();
        // Comments on a Design are read on its first File, whichever page draws the screen.
        let member = artifact.version.primary.clone();
        let mut locator = FileLocator::Whole;
        let mut note = String::new();
        if let Some(screen) = &screen {
            let design = self.base_design(Some(&artifact.version))?;
            let Some(found) = design.screens.iter().find(|known| known.id == *screen) else {
                return Err(invalid(format!(
                    "the Design has no screen '{screen}'; its screens are {}",
                    design
                        .screens
                        .iter()
                        .map(|known| known.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            };
            let part = part.filter(|_| named.is_some());
            if named.is_some() && part.is_none() {
                note = "The part was not found just once on that screen, so the question \
                        stands on the screen. "
                    .into();
            }
            let (selector, words, control, [x, y, width, height]) = match part {
                Some(part) => (Some(part.selector), part.words, part.control, part.place),
                None => (
                    None,
                    String::new(),
                    false,
                    [SCREEN_PIN[0], SCREEN_PIN[1], 0, 0],
                ),
            };
            locator = FileLocator::Design {
                screen: screen.clone(),
                state: None,
                flow: None,
                step: None,
                title: found.title.clone(),
                selector,
                words,
                control,
                x,
                y,
                width,
                height,
                wish: None,
            };
        }
        note.push_str("Asked. Do not wait: end your turn; the answer starts a new one.");

        self.in_immediate_write(|workspace| {
            check()?;
            workspace.may_ask(&artifact_id, caller)?;
            let conn = &workspace.connection;
            if let Some(open) = design_questions::open_of_chat(conn, &caller.chat_id, &artifact_id)?
            {
                return Err(invalid(format!(
                    "you already asked “{}” (comment {}). Ask one question at a time: the next \
                     after that one is answered or closed",
                    open.question, open.discussion_id
                )));
            }
            let id = crate::discussions::artifacts::ask_question(
                conn,
                &artifact_id,
                &version,
                &member,
                &locator,
                &body,
                &name,
            )?;
            let turn = caller
                .turn_id
                .as_deref()
                .ok_or_else(|| invalid(Refused::NoTurnYet.words(false)))?;
            design_questions::asked(
                conn,
                &id,
                &artifact_id,
                &caller.chat_id,
                turn,
                sent_to.as_deref(),
            )?;
            let asked = DesignAsked {
                artifact_id: artifact_id.clone(),
                comment: id,
                screen: screen.clone(),
                note: note.clone(),
            };
            write_scope::save_outcome(conn, &request_id, &input, &asked)?;
            Ok(asked)
        })
    }

    /// Only the lead of a running turn in a Chat about this Design asks.
    fn may_ask(&self, artifact_id: &str, caller: &AppCaller) -> Result<(), Error> {
        match judge(
            &self.connection,
            caller,
            DesignCommandTarget::Design(artifact_id),
        )?
        .may
        {
            Ok(_) => Ok(()),
            // The turn that saved with `artifact revise`, or a later one of its Chat.
            Err(Refused::NotSentFromHere)
                if design_questions::chat_is_about(
                    &self.connection,
                    &caller.chat_id,
                    artifact_id,
                )? =>
            {
                Ok(())
            }
            Err(Refused::Run) => Err(invalid("an Automation run cannot ask a question")),
            Err(Refused::Adviser) => Err(invalid(
                "an adviser cannot ask the person; tell the lead Agent what you would ask",
            )),
            Err(Refused::Trashed) => Err(invalid("this Chat is in the trash")),
            Err(Refused::NoTurnYet) => Err(invalid(Refused::NoTurnYet.words(false))),
            Err(Refused::TurnOver) => Err(invalid("this turn has ended")),
            Err(Refused::Stopped) => Err(invalid("the person stopped this request")),
            Err(Refused::SentToAnother | Refused::NotSentFromHere) => Err(invalid(
                "only an Agent that works on this Design in this Chat can ask about it",
            )),
        }
    }

    /// Nothing may wait for the answer: what was changed is saved first.
    fn saved_before_asking(
        &mut self,
        artifact_id: &str,
        caller: &AppCaller,
        scratchpad: &Path,
    ) -> Result<(), Error> {
        let mut unsaved = self.design_folder_changed(scratchpad, artifact_id);
        if let Some(attempt) = self.read_attempt(artifact_id, &caller.chat_id, scratchpad)? {
            let base = self.attempt_base(&attempt)?;
            // What `design open` put there itself is not a change.
            unsaved |= delivered_parts(&self.connection, &attempt.id)?
                .iter()
                .any(|part| part != CONVERTED_PART)
                || read_record(&self.connection, &attempt.id)?.design
                    != Some(self.base_design(base.as_ref())?);
        }
        if unsaved {
            return Err(invalid(format!(
                "save first: your folder has changes that are in no version yet. Run \
                 `ticketd design save {artifact_id}`, then ask."
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_found_by_its_words_only_when_one_has_them() {
        let page = r##"[
            {"selector":"h1","words":"Pay","x":0,"y":0,"width":100,"height":20},
            {"selector":"#pay","words":"Pay $76","name":"Pay $76 button","control":true,
             "x":39,"y":400,"width":312,"height":60},
            {"selector":"p","words":"Total","x":0,"y":300,"width":100,"height":20},
            {"selector":"span","words":"Total","x":0,"y":330,"width":100,"height":20}
        ]"##;
        let found = |named| design_part(page, named, (390, 800));

        assert_eq!(
            found("Pay $76 button").map(|part| (part.selector, part.place)),
            Some(("#pay".to_owned(), [1000, 5000, 8000, 750]))
        );
        assert_eq!(found("Total"), None);
        assert_eq!(found("Basket"), None);
        assert_eq!(
            found("pay").map(|part| part.selector),
            Some("h1".to_owned())
        );
        assert_eq!(design_part("not a list", "Pay", (390, 800)), None);
    }
}
