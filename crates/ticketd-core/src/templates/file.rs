use std::{collections::HashSet, fmt, io::Read, marker::PhantomData};

use pulldown_cmark::{Event, Options, Parser, Tag};
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, MapAccess, Visitor},
    ser::SerializeMap,
};

use crate::{FieldType, Status, TicketTagColor, workflows::name_key};

pub const MAX_TEMPLATE_BYTES: u64 = 1_000_000;

#[derive(Debug, thiserror::Error)]
pub enum TemplateError {
    #[error("The template file is too large. A template is at most {MAX_TEMPLATE_BYTES} bytes.")]
    TooLarge,
    #[error(
        "The template file is damaged, so a part of it may be missing. Ask for it again. ({0})"
    )]
    Damaged(String),
    #[error("This file does not identify itself as a ticketd template.")]
    WrongKind,
    #[error(
        "This file needs a newer ticketd: it is in template format {0}. Update ticketd, then open it again."
    )]
    Format(u64),
    #[error("This file has an entry ticketd doesn't know: {0}. Nothing was added.")]
    Unknown(String),
    #[error("{path}: {message}")]
    Invalid { path: String, message: String },
    #[error("Could not read the template file: {0}")]
    Io(#[from] std::io::Error),
}

fn invalid(path: impl Into<String>, message: impl Into<String>) -> TemplateError {
    TemplateError::Invalid {
        path: path.into(),
        message: message.into(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub(super) ticketd: String,
    pub(super) format: u64,
    pub(super) name: String,
    pub(super) version: u64,
    pub(super) author: String,
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub(super) audience: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) color: Option<TicketTagColor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) search: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) types: Vec<TemplateType>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) workflows: Vec<TemplateWorkflow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) fields: Vec<TemplateField>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) tags: Vec<TemplateTag>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) works_with: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) instructions: Vec<TemplateInstruction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) agents: Vec<TemplateAgent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) examples: Vec<TemplateExample>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateType {
    pub(super) name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) about: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) color: Option<TicketTagColor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) workflow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) agent: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) starting_description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateWorkflow {
    pub(super) name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) about: Option<String>,
    pub(super) steps: Vec<TemplateStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateStep {
    pub(super) name: String,
    pub(super) kind: Status,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) start: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) default: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) color: Option<TicketTagColor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) about: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) who: Option<TemplateWho>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) always_asks: Option<bool>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) only_outcomes: bool,
    #[serde(default, skip_serializing_if = "NamedValues::is_empty")]
    pub(super) on: NamedValues<String>,
    #[serde(default, skip_serializing_if = "NamedValues::is_empty")]
    pub(super) back: NamedValues<String>,
    #[serde(default, skip_serializing_if = "NamedValues::is_empty")]
    pub(super) pause: NamedValues<String>,
    #[serde(default, skip_serializing_if = "NamedValues::is_empty")]
    pub(super) end: NamedValues<String>,
}

impl TemplateStep {
    pub(super) fn outcome_groups(&self) -> [(&'static str, &[(String, String)]); 4] {
        [
            ("on", &self.on.0),
            ("back", &self.back.0),
            ("pause", &self.pause.0),
            ("end", &self.end.0),
        ]
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub(super) enum TemplateWho {
    Person(TemplatePerson),
    Agent(TemplateStepAgent),
}

impl<'de> Deserialize<'de> for TemplateWho {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Who;

        impl<'de> Visitor<'de> for Who {
            type Value = TemplateWho;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("you, holder, nobody, or an Agent assignment")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                TemplatePerson::deserialize(de::value::StrDeserializer::new(value))
                    .map(TemplateWho::Person)
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                TemplateStepAgent::deserialize(de::value::MapAccessDeserializer::new(map))
                    .map(TemplateWho::Agent)
            }
        }

        deserializer.deserialize_any(Who)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TemplatePerson {
    You,
    Holder,
    Nobody,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateStepAgent {
    pub(super) agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) starts: Option<TemplateStart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) access: Option<TemplateAccess>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) says: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TemplateStart {
    Manual,
    Automatic,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TemplateAccess {
    Read,
    Check,
    Edit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateField {
    pub(super) name: String,
    #[serde(rename = "type")]
    pub(super) kind: FieldType,
    #[serde(default, skip_serializing_if = "NamedValues::is_empty")]
    pub(super) options: NamedValues<TicketTagColor>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) on_cards: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateTag {
    pub(super) name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) color: Option<TicketTagColor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) one_of: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateInstruction {
    pub(super) name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) read_for: Option<String>,
    pub(super) body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateAgent {
    pub(super) name: String,
    pub(super) role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) picture: Option<String>,
    pub(super) runs_with: String,
    pub(super) instructions: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateExample {
    #[serde(rename = "type")]
    pub(super) ticket_type: Option<String>,
    pub(super) title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) ask: Option<String>,
    #[serde(default, skip_serializing_if = "NamedValues::is_empty")]
    pub(super) fields: NamedValues<ExampleValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    /// One note for each step of the walkthrough; an empty one says nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    says: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<TemplateResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture: Option<TemplatePicture>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateResult {
    lead: String,
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open: Option<String>,
    proof: String,
}

/// The names of the drawing an app shows beside the example. One it does not
/// know gets a plain drawing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplatePicture {
    shape: String,
    thing: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum ExampleValue {
    Text(String),
    Bool(bool),
    Number(serde_json::Number),
    Options(Vec<String>),
}

#[derive(Debug, Clone)]
pub(super) struct NamedValues<T>(pub Vec<(String, T)>);

impl<T> Default for NamedValues<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> NamedValues<T> {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<T: Serialize> Serialize for NamedValues<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in &self.0 {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for NamedValues<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Values<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Values<T> {
            type Value = NamedValues<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object with unique names")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut names = HashSet::new();
                let mut entries = Vec::new();
                while let Some((name, value)) = map.next_entry::<String, T>()? {
                    if !names.insert(name_key(&name)) {
                        return Err(de::Error::custom(format!(
                            "the name {name:?} appears twice"
                        )));
                    }
                    entries.push((name, value));
                }
                Ok(NamedValues(entries))
            }
        }

        deserializer.deserialize_map(Values(PhantomData))
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

fn require_name(path: &str, name: &str) -> Result<(), TemplateError> {
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err(invalid(path, "give this part a name on one line"));
    }
    Ok(())
}

fn unique<'a>(path: &str, names: impl IntoIterator<Item = &'a str>) -> Result<(), TemplateError> {
    let mut seen = HashSet::new();
    for (index, name) in names.into_iter().enumerate() {
        let path = format!("{path}[{index}].name");
        require_name(&path, name)?;
        if !seen.insert(name_key(name)) {
            return Err(invalid(path, format!("the name {name:?} appears twice")));
        }
    }
    Ok(())
}

fn note(found: &mut Vec<TemplateError>, result: Result<(), TemplateError>) {
    found.extend(result.err());
}

impl TemplateWorkflow {
    fn check(&self, path: &str, found: &mut Vec<TemplateError>) {
        if self.steps.len() > 50 {
            found.push(invalid(path, "a Workflow can have at most 50 steps"));
        }
        note(
            found,
            unique(
                &format!("{path}.steps"),
                self.steps.iter().map(|step| step.name.as_str()),
            ),
        );
        if !self.steps.iter().any(|step| step.kind == Status::Done) {
            found.push(invalid(path, "a Workflow needs a Done step"));
        }
        if self.steps.iter().filter(|step| step.start).count() != 1 {
            found.push(invalid(path, "choose one start step"));
        }
        let names: HashSet<_> = self.steps.iter().map(|step| name_key(&step.name)).collect();
        let mut defaults = Vec::new();
        for (index, step) in self.steps.iter().enumerate() {
            let path = format!("{path}.steps[{index}]");
            if (step.start && !step.kind.is_local_progress()) || step.kind == Status::Duplicate {
                found.push(invalid(&path, "choose a valid kind for this step"));
            }
            if matches!(name_key(&step.name).as_str(), "needs info" | "duplicate") {
                found.push(invalid(
                    &path,
                    "that name is reserved for a shared destination",
                ));
            }
            if step.default {
                if defaults.contains(&step.kind) {
                    found.push(invalid(&path, "choose one default for this kind"));
                }
                defaults.push(step.kind);
            }
            let mut outcomes = HashSet::new();
            for (group, entries) in step.outcome_groups() {
                let group_path = format!("{path}.{group}");
                for (name, target) in entries {
                    note(found, require_name(&group_path, name));
                    if !outcomes.insert(name_key(name)) {
                        found.push(invalid(
                            &group_path,
                            format!("the outcome {name:?} appears twice"),
                        ));
                    }
                    let target_key = name_key(target);
                    if target_key == name_key(&step.name)
                        || (!names.contains(&target_key)
                            && !matches!(target_key.as_str(), "needs info" | "duplicate"))
                    {
                        found.push(invalid(
                            &group_path,
                            format!(
                                "where {name:?} leads, {target:?}, is not another step in this Workflow"
                            ),
                        ));
                    }
                }
            }
            if outcomes.len() > 20 {
                found.push(invalid(path, "a step can have at most 20 outcomes"));
            }
        }
    }
}

/// A template must stand on its own. A formatted reference would depend on a
/// private Workspace record, while a command or URL shown in code stays literal.
fn portable(path: &str, text: &str) -> Result<(), TemplateError> {
    if !text.to_ascii_lowercase().contains("ticketd") && !text.contains('&') {
        return Ok(());
    }
    let private_reference = Parser::new_ext(text, Options::ENABLE_TABLES).any(|event| {
        matches!(event,
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. })
                if dest_url.to_ascii_lowercase().starts_with("ticketd://")
        )
    });
    if private_reference {
        return Err(invalid(path, "remove the link to a private ticketd record"));
    }
    Ok(())
}

fn portable_texts<'a>(
    prefix: &str,
    texts: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> Result<(), TemplateError> {
    for (key, text) in texts {
        if let Some(text) = text {
            portable(&format!("{prefix}.{key}"), text)?;
        }
    }
    Ok(())
}

impl TemplateExample {
    fn validate(&self, path: &str) -> Result<(), TemplateError> {
        require_name(&format!("{path}.title"), &self.title)?;
        // As many notes as a Workflow can have steps.
        if self.says.len() > 50 {
            return Err(invalid(
                format!("{path}.says"),
                "an example can have at most 50 notes",
            ));
        }
        portable_texts(path, [("ask", self.ask.as_deref())])?;
        for (index, note) in self.says.iter().enumerate() {
            portable(&format!("{path}.says[{index}]"), note)?;
        }
        if let Some(result) = &self.result {
            let path = format!("{path}.result");
            require_name(&format!("{path}.lead"), &result.lead)?;
            if result.text.trim().is_empty() {
                return Err(invalid(format!("{path}.text"), "say what came back"));
            }
            require_name(&format!("{path}.proof"), &result.proof)?;
            if let Some(open) = &result.open {
                require_name(&format!("{path}.open"), open)?;
            }
            portable_texts(
                &path,
                [
                    ("lead", Some(result.lead.as_str())),
                    ("text", Some(result.text.as_str())),
                    ("open", result.open.as_deref()),
                    ("proof", Some(result.proof.as_str())),
                ],
            )?;
        }
        if let Some(picture) = &self.picture {
            require_name(&format!("{path}.picture.shape"), &picture.shape)?;
            require_name(&format!("{path}.picture.thing"), &picture.thing)?;
        }
        Ok(())
    }
}

impl Template {
    pub fn read_from(reader: impl Read) -> Result<Self, TemplateError> {
        let mut bytes = Vec::new();
        reader
            .take(MAX_TEMPLATE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::read(&bytes)
    }

    pub fn read(bytes: &[u8]) -> Result<Self, TemplateError> {
        let template = Self::parse(bytes)?;
        template.validate()?;
        Ok(template)
    }

    /// Reads a file that may still be unfinished: see [`Template::missing`]. What is
    /// damaged, too large, newer or unknown is refused as in a finished one.
    pub fn read_draft(bytes: &[u8]) -> Result<Self, TemplateError> {
        Self::parse(bytes)
    }

    fn parse(bytes: &[u8]) -> Result<Self, TemplateError> {
        if bytes.len() as u64 > MAX_TEMPLATE_BYTES {
            return Err(TemplateError::TooLarge);
        }
        #[derive(Deserialize)]
        struct Header {
            ticketd: Option<String>,
            format: Option<u64>,
        }
        let header: Header = serde_json::from_slice(bytes)
            .map_err(|error| TemplateError::Damaged(error.to_string()))?;
        if header.ticketd.as_deref() != Some("template") {
            return Err(TemplateError::WrongKind);
        }
        match header.format {
            Some(1) => {}
            Some(format) => return Err(TemplateError::Format(format)),
            None => return Err(invalid("format", "give the template format")),
        }
        let mut parser = serde_json::Deserializer::from_slice(bytes);
        let template: Self = serde_path_to_error::deserialize(&mut parser).map_err(|error| {
            let path = error.path().to_string();
            let message = error.inner().to_string();
            if let Some(key) = message
                .strip_prefix("unknown field `")
                .and_then(|message| message.split('`').next())
            {
                return TemplateError::Unknown(if path == "." {
                    key.into()
                } else if path.rsplit('.').next() == Some(key) {
                    path
                } else {
                    format!("{path}.{key}")
                });
            }
            invalid(path, message)
        })?;
        Ok(template)
    }

    pub fn write(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self).map(|mut text| {
            text.push('\n');
            text
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn validate(&self) -> Result<(), TemplateError> {
        if self.ticketd != "template" {
            return Err(TemplateError::WrongKind);
        }
        if self.format != 1 {
            return Err(TemplateError::Format(self.format));
        }
        match self.problems().into_iter().next() {
            Some(problem) => Err(problem),
            None => Ok(()),
        }
    }

    /// Everything that keeps this from being a finished template, in the order of the file.
    pub(super) fn problems(&self) -> Vec<TemplateError> {
        let mut found = Vec::new();
        note(&mut found, require_name("name", &self.name));
        note(&mut found, require_name("author", &self.author));
        note(
            &mut found,
            unique("types", self.types.iter().map(|entry| entry.name.as_str())),
        );
        note(
            &mut found,
            unique(
                "workflows",
                self.workflows.iter().map(|entry| entry.name.as_str()),
            ),
        );
        note(
            &mut found,
            unique(
                "fields",
                self.fields.iter().map(|entry| entry.name.as_str()),
            ),
        );
        note(
            &mut found,
            unique("tags", self.tags.iter().map(|entry| entry.name.as_str())),
        );
        note(
            &mut found,
            unique(
                "instructions",
                self.instructions.iter().map(|entry| entry.name.as_str()),
            ),
        );
        note(
            &mut found,
            unique(
                "agents",
                self.agents.iter().map(|entry| entry.name.as_str()),
            ),
        );
        for (index, kind) in self.types.iter().enumerate() {
            let texts = portable_texts(
                &format!("types[{index}]"),
                [
                    ("about", kind.about.as_deref()),
                    ("starting_description", kind.starting_description.as_deref()),
                ],
            );
            note(&mut found, texts);
        }
        for (index, instruction) in self.instructions.iter().enumerate() {
            let body = format!("instructions[{index}].body");
            note(&mut found, portable(&body, &instruction.body));
        }
        for (index, agent) in self.agents.iter().enumerate() {
            let path = format!("agents[{index}]");
            if agent
                .runs_with
                .parse::<crate::harnesses::HarnessKey>()
                .is_err()
            {
                found.push(invalid(
                    format!("{path}.runs_with"),
                    "name an app in lowercase letters, digits and hyphens",
                ));
            }
            for (field, text, limit) in [
                (
                    "name",
                    &agent.name,
                    crate::automations::AUTOMATION_NAME_LIMIT,
                ),
                ("role", &agent.role, crate::agents::DESCRIPTION_LIMIT),
                (
                    "instructions",
                    &agent.instructions,
                    crate::agents::MARKDOWN_LIMIT,
                ),
            ] {
                if text.chars().count() > limit {
                    found.push(invalid(
                        format!("{path}.{field}"),
                        format!("use at most {limit} characters"),
                    ));
                }
            }
            if agent
                .picture
                .as_ref()
                .is_some_and(|picture| picture.trim().chars().count() > crate::agents::AVATAR_LIMIT)
            {
                found.push(invalid(
                    format!("{path}.picture"),
                    format!("use at most {} characters", crate::agents::AVATAR_LIMIT),
                ));
            }
            let says = format!("{path}.instructions");
            note(&mut found, portable(&says, &agent.instructions));
        }
        for (index, example) in self.examples.iter().enumerate() {
            note(&mut found, example.validate(&format!("examples[{index}]")));
        }
        for (index, workflow) in self.workflows.iter().enumerate() {
            let path = format!("workflows[{index}]");
            workflow.check(&path, &mut found);
            note(
                &mut found,
                portable_texts(&path, [("about", workflow.about.as_deref())]),
            );
            for (index, step) in workflow.steps.iter().enumerate() {
                let step_path = format!("{path}.steps[{index}]");
                note(
                    &mut found,
                    portable_texts(&step_path, [("about", step.about.as_deref())]),
                );
                if let Some(TemplateWho::Agent(agent)) = &step.who {
                    let who = format!("{step_path}.who");
                    note(
                        &mut found,
                        portable_texts(&who, [("says", agent.says.as_deref())]),
                    );
                }
            }
        }
        for (index, field) in self.fields.iter().enumerate() {
            if field.kind == FieldType::Agent {
                found.push(invalid(
                    format!("fields[{index}].type"),
                    "the Agent field belongs to the Workspace or Project",
                ));
            }
            if !field.options.is_empty()
                && !matches!(field.kind, FieldType::Single | FieldType::Multiple)
            {
                found.push(invalid(
                    format!("fields[{index}].options"),
                    "only choice fields have options",
                ));
            }
            for (name, _) in &field.options.0 {
                note(
                    &mut found,
                    require_name(&format!("fields[{index}].options"), name),
                );
            }
        }
        found
    }
}
