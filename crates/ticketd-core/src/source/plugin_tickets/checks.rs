use super::*;
use crate::plugins::{CheckFinding, CheckState};
use std::sync::Arc;

const SAMPLE_TIME: Duration = Duration::from_secs(8);

type BeforeSend = dyn Fn(&mut dyn FnMut()) -> Result<(), String> + Send + Sync;

pub async fn check_ticket_reads(
    program: &Program,
    connector: &str,
    before_send: impl Fn(&mut dyn FnMut()) -> Result<(), String> + Send + Sync + 'static,
) -> Vec<CheckFinding> {
    let mut report = Samples {
        program,
        connector,
        inventory: program.tools(),
        before_send: Arc::new(before_send),
        findings: Vec::new(),
    };
    if let Err(error) = check_tools(&report.inventory) {
        // Only check_tools constructs this message, using the fixed contract names.
        let mut message = error.to_string();
        message
            .push_str(" Match the tool names and argument schemas in the ticket source contract.");
        report.finding(None, CheckState::Fix, message);
    } else {
        report.finding(
            None,
            CheckState::Passed,
            "Listed the separate ticket source tools.",
        );
        report.run().await;
    }
    report.findings
}

struct Samples<'a> {
    program: &'a Program,
    connector: &'a str,
    inventory: Vec<Tool>,
    before_send: Arc<BeforeSend>,
    findings: Vec<CheckFinding>,
}

impl Samples<'_> {
    fn finding(&mut self, tool: Option<&str>, state: CheckState, message: impl Into<String>) {
        self.findings.push(CheckFinding {
            connector: self.connector.to_owned(),
            tool: tool.map(str::to_owned),
            state,
            message: message.into(),
        });
    }

    async fn run(&mut self) {
        self.read(ME, Map::new(), Read::Source, |label: &Label| {
            valid_label(ME, label)
        })
        .await;
        let places = self
            .read(
                LIST_PLACES,
                Map::new(),
                Read::Source,
                |items: &Items<Label>| {
                    let mut seen = HashSet::new();
                    for place in &items.items {
                        valid_label(LIST_PLACES, place)?;
                        if !seen.insert(&place.id) {
                            return Err(malformed(LIST_PLACES, "place IDs must be unique"));
                        }
                    }
                    Ok(())
                },
            )
            .await;
        let Some(place) = places.and_then(|items| items.items.into_iter().next()) else {
            self.finding(
                Some(LIST),
                CheckState::Skipped,
                "Give the signed-in account access to a place to sample its tickets.",
            );
            return;
        };
        let page = self
            .read(
                LIST,
                Map::from_iter([("place".into(), json!(&place.id))]),
                Read::Source,
                |page: &IssuePage| {
                    for issue in &page.items {
                        if issue.place != place.id {
                            return Err(malformed(LIST, "a ticket belongs to a different place"));
                        }
                        valid_issue(LIST, issue)?;
                    }
                    Ok(())
                },
            )
            .await;
        let Some(ticket) = page.and_then(|page| page.items.into_iter().next()) else {
            self.finding(Some(GET), CheckState::Skipped, "Use an account with a ticket on the first page to sample ticket and comment reads.");
            return;
        };
        let input = Map::from_iter([("id".into(), json!(&ticket.id))]);
        self.read(GET, input.clone(), Read::Ticket, |issue: &Issue| {
            if issue.id != ticket.id || issue.place != ticket.place {
                return Err(malformed(GET, "expected the requested ticket"));
            }
            valid_issue(GET, issue)
        })
        .await;
        if self.inventory.iter().any(|tool| tool.name == COMMENTS) {
            self.read(COMMENTS, input, Read::Ticket, |items: &Items<Comment>| {
                for comment in &items.items {
                    nonempty(COMMENTS, "id", &comment.id)?;
                    if let Some(url) = &comment.url {
                        check_url(COMMENTS, url)?;
                    }
                    timestamp(COMMENTS, "created", &comment.created)?;
                    if let Some(time) = &comment.updated {
                        timestamp(COMMENTS, "updated", time)?;
                    }
                }
                Ok(())
            })
            .await;
        }
    }

    async fn read<T: DeserializeOwned>(
        &mut self,
        name: &'static str,
        input: Map<String, Value>,
        read: Read,
        validate: impl FnOnce(&T) -> Result<(), SourceError>,
    ) -> Option<T> {
        let original = self
            .inventory
            .iter()
            .find(|tool| tool.name == name)?
            .clone();
        let before_send = self.before_send.clone();
        let answer = self
            .program
            .call_guarded(
                name,
                input,
                Instant::now() + SAMPLE_TIME,
                move |live, send| {
                    if live.name != name
                        || live.input_schema != original.input_schema
                        || live.output_schema != original.output_schema
                        || live.annotations.as_ref().is_some_and(|annotations| {
                            annotations.read_only_hint == Some(false)
                                || annotations.destructive_hint == Some(true)
                        })
                    {
                        return Err(
                            "The declared ticket read no longer has a safe read shape.".into()
                        );
                    }
                    before_send(send)
                },
            )
            .await;
        let answer = decode(name, answer, read).and_then(|answer| {
            validate(&answer)?;
            Ok(answer)
        });
        match answer {
            Ok(answer) => {
                self.finding(
                    Some(name),
                    CheckState::Passed,
                    "Ticket source read completed.",
                );
                Some(answer)
            }
            Err(_) => {
                self.finding(Some(name), CheckState::Fix,
                    "Check this ticket tool's read annotation, reply format and account access against the ticket source contract.");
                None
            }
        }
    }
}

fn valid_label(tool: &str, label: &Label) -> Result<(), SourceError> {
    nonempty(tool, "id", &label.id)?;
    nonempty(tool, "name", &label.name)
}

fn valid_issue(tool: &str, issue: &Issue) -> Result<(), SourceError> {
    for (field, value) in [
        ("id", &issue.id),
        ("place", &issue.place),
        ("name", &issue.name),
        ("title", &issue.title),
    ] {
        nonempty(tool, field, value)?;
    }
    check_url(tool, &issue.url)?;
    timestamp(tool, "created", &issue.created)?;
    timestamp(tool, "updated", &issue.updated)?;
    Ok(())
}
