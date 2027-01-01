//! The ticket-only MCP tools of an approved program plugin.

mod checks;
pub use checks::check_ticket_reads;

use std::{
    collections::{BTreeMap, HashSet},
    future::{Future, pending},
    time::{Duration, Instant},
};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rmcp::model::{CallToolResult, Tool};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use crate::plugins::{
    self, Answer, ApprovedPlugin, Fault, Given, PluginRegistry, Program, Purpose, ReadFault,
    ServerEntry, StartError,
};

use super::{
    Asking, Capability, ChoiceOption, ConfigSchema, ConfigValues, ConnectionCheck, ConnectionInfo,
    Conversation, DerivedConfiguration, DestinationRules, ExternalComment, ExternalIdentity,
    ExternalIssue, ExternalRef, ExternalState, Facts, FieldIssue, FieldKind, OptionSource,
    SchemaField, SignInGuidance, SourceDescription, SourceDescriptor, SourceError,
    SourcePresentation, StateCategory, TicketSource, Which,
    contract::{Conversations, DiscoveryPage, FetchedIssue, SkippedPartition},
};
use ticketd_source_sdk::TargetPresentation;

const PLACES: &str = "places";
const MAX_PLACES: usize = 25;
const LOOKUP_PAGES: usize = 20;
const CALL_LIMIT: Duration = Duration::from_secs(60);
const ME: &str = "tickets_me";
const LIST_PLACES: &str = "tickets_places";
const LIST: &str = "tickets_list";
const GET: &str = "tickets_get";
const COMMENTS: &str = "tickets_comments";
pub(super) const CREATE: &str = "tickets_create";

pub(super) fn creation_input(request: &super::PublishRequest, once: &str) -> Map<String, Value> {
    Map::from_iter([
        ("place".into(), json!(request.destination)),
        ("title".into(), json!(request.title)),
        ("body".into(), json!(request.body)),
        ("once".into(), json!(once)),
    ])
}

#[derive(Clone, Copy)]
enum Read {
    Source,
    Ticket,
}

const TICKET_TOOLS: [(&str, &[&str], &[&str]); 6] = [
    (ME, &[], &[]),
    (LIST_PLACES, &[], &[]),
    (LIST, &["place"], &["page"]),
    (GET, &["id"], &[]),
    (COMMENTS, &["id"], &[]),
    (CREATE, &["place", "title", "body", "once"], &[]),
];

pub(crate) fn check_tools(tools: &[Tool]) -> Result<(), SourceError> {
    for (name, required, optional) in TICKET_TOOLS {
        let Some(tool) = tools.iter().find(|tool| tool.name == name) else {
            if matches!(name, COMMENTS | CREATE) {
                continue;
            }
            return Err(SourceError::Protocol(format!(
                "The program must offer {name}."
            )));
        };
        if name == CREATE {
            check_tool_input(tool, required, optional)?;
        } else {
            check_read_tool(tool, tool)?;
        }
    }
    Ok(())
}

fn check_tool_input(tool: &Tool, required: &[&str], optional: &[&str]) -> Result<(), SourceError> {
    let name = &tool.name;
    let schema = tool.input_schema.as_ref();
    let properties = schema.get("properties").and_then(Value::as_object);
    let declared_required = schema.get("required").and_then(Value::as_array);
    let is_required = |field: &str| {
        declared_required
            .is_some_and(|fields| fields.iter().any(|value| value.as_str() == Some(field)))
    };
    if schema.get("type").and_then(Value::as_str) != Some("object")
        || required.iter().any(|field| {
            !is_required(field)
                || properties
                    .and_then(|fields| fields.get(*field))
                    .and_then(|schema| schema.get("type"))
                    .and_then(Value::as_str)
                    != Some("string")
        })
        || optional.iter().any(|field| is_required(field))
        || declared_required.is_some_and(|fields| {
            fields
                .iter()
                .any(|value| value.as_str().is_none_or(|key| !required.contains(&key)))
        })
    {
        return Err(SourceError::Protocol(format!(
            "The input fields of {name} do not match the ticket source contract."
        )));
    }
    Ok(())
}

fn check_read_tool(original: &Tool, live: &Tool) -> Result<(), SourceError> {
    if live.name != original.name
        || live.input_schema != original.input_schema
        || live.output_schema != original.output_schema
        || live.annotations.as_ref().is_some_and(|annotations| {
            annotations.read_only_hint == Some(false) || annotations.destructive_hint == Some(true)
        })
    {
        return Err(malformed(
            &original.name,
            "expected a safe read tool with the declared ticket shape",
        ));
    }
    let Some((_, required, optional)) = TICKET_TOOLS
        .iter()
        .find(|(name, _, _)| live.name.as_ref() == *name && *name != CREATE)
    else {
        return Err(malformed(&original.name, "expected a ticket read"));
    };
    check_tool_input(live, required, optional)
}

async fn call_ticket_read(
    program: &Program,
    name: &'static str,
    input: Map<String, Value>,
    preflight: Option<&super::publication::PublicationSend>,
) -> Result<Answer, Fault> {
    let original = program.tools().into_iter().find(|tool| tool.name == name);
    let Some(original) = original else {
        return Err(Fault::NotSent(format!(
            "The program has no current listing for {name}."
        )));
    };
    let limit = Instant::now() + CALL_LIMIT;
    let deadline = preflight
        .and_then(|send| send.deadline)
        .map_or(limit, |d| d.min(limit));
    let fence = preflight.and_then(|send| send.fence.clone());
    program
        .call_guarded(name, input, deadline, move |live, write| {
            check_read_tool(&original, live).map_err(|error| error.to_string())?;
            if let Some(fence) = &fence {
                fence(None, write).map_err(|error| error.to_string())?;
            } else {
                write();
            }
            Ok(())
        })
        .await
}

#[derive(Clone)]
pub(in crate::source) struct PluginSource {
    registry: PluginRegistry,
    pub(in crate::source) plugin: String,
    pub(in crate::source) revision: String,
    pub(in crate::source) generation: uuid::Uuid,
    pub(in crate::source) approval: String,
    pub(in crate::source) server: ServerEntry,
    pub(in crate::source) sign_in_target: String,
    pub(super) recovery_server: [u8; 32],
    pub(in crate::source) provider: String,
    pub(in crate::source) name: String,
    place: String,
    items: Option<ticketd_source_sdk::ItemName>,
}

impl PluginSource {
    pub(in crate::source) fn new(
        registry: PluginRegistry,
        plugin: &ApprovedPlugin,
    ) -> Option<Self> {
        if plugin.name_reserved {
            return None;
        }
        let server = plugin
            .folder
            .servers
            .iter()
            .find(|server| server.program.is_some() && server.tickets.is_some())?;
        let tickets = server.tickets.as_ref()?;
        Some(Self {
            registry,
            plugin: plugin.folder.name.clone(),
            revision: plugin.revision.clone(),
            generation: plugin.generation,
            approval: plugin.approval_id(),
            server: server.clone(),
            sign_in_target: plugin.ticket_sign_in_target(&server.name),
            recovery_server: plugin.server_connection_fingerprint(server),
            provider: tickets.id.clone(),
            name: plugin.folder.display_name.clone(),
            place: tickets.place.clone(),
            items: tickets.items.clone(),
        })
    }

    pub(in crate::source) fn program_stopped(&self, connection_id: &str) -> bool {
        self.registry.program_stopped(
            &self.plugin,
            &self.server.name,
            Purpose::TicketSource(connection_id.to_owned()),
        )
    }

    pub(in crate::source) fn retry_program(&self, connection_id: &str) {
        self.registry.retry_wait(
            &self.plugin,
            &self.server.name,
            Purpose::TicketSource(connection_id.to_owned()),
        );
    }

    pub(super) fn remember_saved_inventory(&self, source: &super::SavedSource, tools: &[Tool]) {
        // Draft trials never populate a saved connection's cache. Only copy the
        // reviewed inventory after the person has linked the sign-in.
        let Ok(plugins) = self.registry.list() else {
            return;
        };
        if let Some(plugin) = plugins.into_iter().find(|plugin| {
            plugin.folder.name == self.plugin && plugin.generation == self.generation
        }) {
            let key = PluginRegistry::source_tool_cache_key(
                &self.server.name,
                &source.id,
                &self.plain(&source.config),
            );
            self.registry.remember_program_tools(&plugin, &key, tools);
        }
    }

    fn cached_tools(&self, connection: &str, settings: &ConfigValues) -> Vec<Tool> {
        self.registry
            .cached_source_program_tools(
                &self.plugin,
                &self.server.name,
                (&self.revision, self.generation),
                connection,
                &self.plain(settings),
            )
            .unwrap_or_default()
    }

    pub(super) fn creation_tool(&self, connection: &str, settings: &ConfigValues) -> Option<Tool> {
        let tools = self.cached_tools(connection, settings);
        check_tools(&tools).ok()?;
        tools.into_iter().find(|tool| tool.name == CREATE)
    }

    pub(super) fn cached_capabilities(
        &self,
        connection: &str,
        settings: &ConfigValues,
    ) -> impl Iterator<Item = Capability> {
        let tools = self.cached_tools(connection, settings);
        [
            (CREATE, Capability::Publish),
            (COMMENTS, Capability::Comments),
        ]
        .into_iter()
        .filter_map(move |(name, capability)| {
            (tools.iter().any(|tool| tool.name == name) && check_tools(&tools).is_ok())
                .then_some(capability)
        })
    }

    pub(super) fn plain(&self, settings: &ConfigValues) -> BTreeMap<String, String> {
        self.server
            .sign_in_fields
            .iter()
            .filter(|field| !field.secret)
            .filter_map(|field| {
                settings
                    .get(&field.key)
                    .and_then(Value::as_str)
                    .map(|value| (field.key.clone(), value.to_owned()))
            })
            .collect()
    }

    fn site(&self, settings: &ConfigValues) -> Result<String, SourceError> {
        let mut explicit = Vec::new();
        let mut inferred = Vec::new();
        for field in self
            .server
            .sign_in_fields
            .iter()
            .filter(|field| !field.secret)
        {
            let Some(value) = settings.get(&field.key).and_then(Value::as_str) else {
                continue;
            };
            let Some(address) = installation_url(value) else {
                continue;
            };
            if value.contains("://") {
                explicit.push((&field.key, address));
            } else {
                inferred.push((&field.key, address));
            }
        }
        let candidates = if explicit.is_empty() {
            inferred
        } else {
            explicit
        };
        let Some((_, site)) = candidates.first() else {
            return Ok(String::new());
        };
        if candidates.iter().any(|(_, candidate)| candidate != site) {
            return Err(SourceError::InvalidConfiguration(
                candidates
                    .iter()
                    .map(|(field, _)| {
                        FieldIssue::for_field(
                            field.as_str(),
                            "leave only one distinct installation address",
                        )
                    })
                    .collect(),
            ));
        }
        Ok(site.clone())
    }

    fn reference(&self, site: &str, id: &str, place: &str) -> ExternalRef {
        ExternalRef {
            identity: ExternalIdentity {
                provider: self.provider.clone(),
                id: at_site(site, id),
            },
            locator: id.to_owned(),
            partition: at_site(site, place),
        }
    }

    pub(super) fn sign_in(&self, by: Asking<'_>) -> Result<ProgramSignIn, SourceError> {
        by.connection.verify_plugin_binding(self)?;
        let settings = self.plain(by.settings);
        for field in self
            .server
            .sign_in_fields
            .iter()
            .filter(|field| !field.secret)
        {
            if settings
                .get(&field.key)
                .is_none_or(|value| value.trim().is_empty() || value.contains('\0'))
            {
                return Err(SourceError::InvalidConfiguration(vec![
                    FieldIssue::for_field(&field.key, "is required"),
                ]));
            }
        }
        self.site(by.settings)?;
        Ok(Self::sign_in_with_keys(by, settings, by.connection.keys()?))
    }

    fn sign_in_with_keys(
        by: Asking<'_>,
        settings: BTreeMap<String, String>,
        keys: &BTreeMap<String, crate::keys::Key>,
    ) -> ProgramSignIn {
        let secrets = keys
            .iter()
            .map(|(field, key)| (field.clone(), key.expose().to_owned()))
            .collect();
        ProgramSignIn {
            settings,
            secrets,
            connection: by.connection.id.clone().unwrap_or_default(),
            source_current: by.connection.program_binding(),
            borrowed: by.connection.borrowed_program_sign_in(),
        }
    }

    pub(super) async fn program(
        &self,
        sign_in: &ProgramSignIn,
        until: Option<Instant>,
    ) -> Result<Program, SourceError> {
        if let Some(borrowed) = &sign_in.borrowed {
            let trial = borrowed
                .trial
                .get_or_try_init(|| {
                    self.registry.try_borrowed_ticket_program(
                        (&self.plugin, &self.server.name),
                        (&self.revision, self.generation),
                        Given {
                            settings: &sign_in.settings,
                            secrets: &sign_in.secrets,
                        },
                        borrowed.current.clone(),
                    )
                })
                .await
                .map_err(start_error)?;
            check_tools(&trial.program().tools())?;
            return Ok(trial.program().clone());
        }
        let deadline = Instant::now() + CALL_LIMIT;
        let program = self
            .registry
            .ticket_source_program_until(
                (&self.plugin, &self.server.name),
                (&self.revision, self.generation),
                sign_in.connection.clone(),
                Given {
                    settings: &sign_in.settings,
                    secrets: &sign_in.secrets,
                },
                until.map_or(deadline, |until| until.min(deadline)),
                sign_in.source_current.clone(),
            )
            .await
            .map_err(start_error)?;
        check_tools(&program.tools())?;
        Ok(program)
    }

    fn answer<T: DeserializeOwned + Send + 'static>(
        &self,
        by: Asking<'_>,
        tool: &'static str,
        input: Map<String, Value>,
        read: Read,
    ) -> Result<T, SourceError> {
        let sign_in = self.sign_in(by)?;
        let error = match self.answer_with_sign_in(by, sign_in, tool, input.clone(), read) {
            Err(error @ SourceError::Unauthenticated(_)) => error,
            result => return result,
        };
        if self.replacement_account(by)?.is_none() {
            return Err(error);
        }
        self.answer_with_sign_in(by, self.sign_in(by)?, tool, input, read)
    }

    fn replacement_account(&self, by: Asking<'_>) -> Result<Option<ConnectionInfo>, SourceError> {
        let Some(replacement) = by.connection.after_provider_refusal()? else {
            return Ok(None);
        };
        let sign_in = Self::sign_in_with_keys(by, self.plain(by.settings), replacement.values());
        let label: Label = self.answer_with_sign_in(by, sign_in, ME, Map::new(), Read::Source)?;
        let account = self.connection_info(by.settings, &label)?;
        by.connection.accept_replacement(replacement, &account)?;
        Ok(Some(account))
    }

    fn answer_with_sign_in<T: DeserializeOwned + Send + 'static>(
        &self,
        by: Asking<'_>,
        sign_in: ProgramSignIn,
        tool: &'static str,
        input: Map<String, Value>,
        read: Read,
    ) -> Result<T, SourceError> {
        let source = self.clone();
        let refresh = by.refresh.cloned();
        let preflight = by.publication_preflight.cloned();
        let task = async move {
            let until = preflight.as_ref().and_then(|send| send.deadline);
            let program = source.program(&sign_in, until).await?;
            if tool == COMMENTS && !program.tools().iter().any(|tool| tool.name == COMMENTS) {
                return Err(SourceError::Unsupported("comments"));
            }
            decode(
                tool,
                call_ticket_read(&program, tool, input, preflight.as_ref()).await,
                read,
            )
        };
        plugins::programs::wait(with_cancellation(refresh, task))
            .map_err(|_| SourceError::Unavailable("The plugin runtime is unavailable.".into()))?
    }

    fn connection_info(
        &self,
        settings: &ConfigValues,
        account: &Label,
    ) -> Result<ConnectionInfo, SourceError> {
        valid_label(ME, account)?;
        Ok(ConnectionInfo {
            account: account.name.clone(),
            account_id: Some(account.id.clone()),
            site: self.site(settings)?,
            tracker_time: None,
            publication_requires_tracker_time: false,
        })
    }

    fn places(&self, by: Asking<'_>) -> Result<Vec<Label>, SourceError> {
        let items: Items<Label> = self.answer(by, LIST_PLACES, Map::new(), Read::Source)?;
        validate_places(&items.items)?;
        Ok(items.items)
    }

    fn issue_page(
        &self,
        by: Asking<'_>,
        place: &str,
        page: Option<Value>,
    ) -> Result<IssuePage, SourceError> {
        let mut input = Map::from_iter([("place".into(), json!(place))]);
        if let Some(page) = page {
            input.insert("page".into(), page);
        }
        let answer: IssuePage = self.answer(by, LIST, input, Read::Source)?;
        if answer.items.iter().any(|issue| issue.place != place) {
            return Err(malformed(LIST, "an issue belongs to a different place"));
        }
        Ok(answer)
    }

    fn read_issue(&self, by: Asking<'_>, id: &str) -> Result<Issue, SourceError> {
        self.answer(
            by,
            GET,
            Map::from_iter([("id".into(), json!(id))]),
            Read::Ticket,
        )
    }

    fn lookup(&self, by: Asking<'_>, place: &str, text: &str) -> Result<Issue, SourceError> {
        match self.read_issue(by, text) {
            Ok(issue) if issue.id == text || issue.name == text || issue.url == text => {
                return if issue.place == place {
                    Ok(issue)
                } else {
                    Err(SourceError::NotFound(
                        "The issue belongs to a different place.".into(),
                    ))
                };
            }
            Ok(_) | Err(SourceError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
        let mut page = None;
        for _ in 0..LOOKUP_PAGES {
            let answer = self.issue_page(by, place, page)?;
            if let Some(issue) = answer
                .items
                .into_iter()
                .find(|issue| issue.name == text || issue.url == text)
            {
                return Ok(issue);
            }
            page = answer.next;
            if page.is_none() {
                break;
            }
        }
        Err(SourceError::NotFound(
            "The selected place has no matching issue. Try its exact name or URL.".into(),
        ))
    }

    pub(super) fn issue(
        &self,
        settings: &ConfigValues,
        from: Issue,
        tool: &str,
    ) -> Result<ExternalIssue, SourceError> {
        for (field, value) in [
            ("id", &from.id),
            ("place", &from.place),
            ("name", &from.name),
            ("title", &from.title),
        ] {
            nonempty(tool, field, value)?;
        }
        check_url(tool, &from.url)?;
        let category = match from.state.as_str() {
            "open" => StateCategory::Open,
            "done" => StateCategory::Completed,
            "not_planned" => StateCategory::NotPlanned,
            "duplicate" => StateCategory::Duplicate,
            _ => StateCategory::Unknown,
        };
        let site = self.site(settings)?;
        let (reference, duplicate_of) = (
            self.reference(&site, &from.id, &from.place),
            from.duplicate_of
                .as_deref()
                .filter(|id| !id.is_empty() && *id != from.id)
                .map(|id| self.reference(&site, id, &from.place)),
        );
        Ok(ExternalIssue {
            reference,
            display: from.name,
            url: from.url,
            repository: from
                .repository
                .as_deref()
                .and_then(crate::project_remote::normalize_project_remote),
            title: from.title,
            body: from.body.unwrap_or_default(),
            state: ExternalState::named(category, from.state),
            assignees: from.assignees.unwrap_or_default(),
            labels: from.labels.unwrap_or_default(),
            created_at: timestamp(tool, "created", &from.created)?,
            updated_at: timestamp(tool, "updated", &from.updated)?,
            author: from.author,
            duplicate_of,
            duplicate_of_url: None,
            duplicate_withdrawn: false,
        })
    }

    fn confirmed_creation(
        &self,
        settings: &ConfigValues,
        destination: &str,
        answer: &CallToolResult,
    ) -> Option<ExternalIssue> {
        // Other parts of a structured reply may contradict the primary issue.
        if plugins::programs::reports_failure(answer) {
            return None;
        }
        let issue: Issue = decode_answer(CREATE, answer, Read::Ticket).ok()?;
        if issue.place != destination
            || (answer.structured_content.is_some()
                && answer
                    .content
                    .iter()
                    .filter_map(|part| part.as_text())
                    .filter_map(|part| serde_json::from_str::<Issue>(&part.text).ok())
                    .any(|other| other.id != issue.id || other.place != issue.place))
        {
            return None;
        }
        self.issue(settings, issue, CREATE).ok()
    }

    fn comments(
        &self,
        by: Asking<'_>,
        reference: &ExternalRef,
    ) -> Result<Conversation, SourceError> {
        if reference.identity.id != at_site(&self.site(by.settings)?, &reference.locator) {
            return Err(SourceError::NotFound(
                "The issue belongs to a different installation.".into(),
            ));
        }
        let answer: Items<Comment> = self.answer(
            by,
            COMMENTS,
            Map::from_iter([("id".into(), json!(reference.locator))]),
            Read::Ticket,
        )?;
        let comments = answer
            .items
            .into_iter()
            .map(|comment| {
                nonempty(COMMENTS, "id", &comment.id)?;
                if let Some(url) = &comment.url {
                    check_url(COMMENTS, url)?;
                }
                let created_at = timestamp(COMMENTS, "created", &comment.created)?;
                let updated_at = comment
                    .updated
                    .as_deref()
                    .map(|time| timestamp(COMMENTS, "updated", time))
                    .transpose()?
                    .unwrap_or_else(|| created_at.clone());
                Ok(ExternalComment {
                    id: comment.id,
                    author: comment.author.unwrap_or_else(|| "Unknown author".into()),
                    body: comment.body,
                    url: comment.url.unwrap_or_default(),
                    created_at,
                    updated_at,
                })
            })
            .collect::<Result<Vec<_>, SourceError>>()?;
        Ok(Conversation {
            comments,
            events: vec![],
        })
    }
}

impl TicketSource for PluginSource {
    fn facts(&self, settings: &ConfigValues) -> Facts {
        let fields = self
            .server
            .sign_in_fields
            .iter()
            .map(|field| {
                form_field(
                    &field.key,
                    &field.title,
                    field.help.clone(),
                    if field.secret {
                        FieldKind::Secret
                    } else {
                        FieldKind::Text { format: None }
                    },
                )
            })
            .chain(std::iter::once(form_field(
                PLACES,
                &self.place,
                None,
                FieldKind::MultiSelect {
                    options: OptionSource::Dynamic {
                        depends_on: self.server.sign_in.clone(),
                    },
                    allow_custom: false,
                    min_items: 1,
                    max_items: MAX_PLACES,
                    format: None,
                },
            )))
            .collect();
        Facts {
            description: SourceDescription {
                descriptor: SourceDescriptor {
                    provider: self.provider.clone(),
                    name: self.name.clone(),
                    contract_version: super::CONTRACT_VERSION,
                    capabilities: vec![Capability::Discover, Capability::Fetch],
                    schema: ConfigSchema { fields },
                },
                presentation: SourcePresentation {
                    hosts: self.server.hosts.clone(),
                    item_name: self.items.clone(),
                    sign_in: SignInGuidance {
                        desktop_hint: Some(
                            "Check the sign-in in Settings › Ticket sources.".into(),
                        ),
                        ..SignInGuidance::default()
                    },
                    target: Some(TargetPresentation {
                        field: PLACES.into(),
                        label: self.place.clone(),
                        example: String::new(),
                        choose: format!("Choose a {}", self.place),
                        add: format!("Add a {}", self.place),
                    }),
                    ..SourcePresentation::default()
                },
            },
            site: self.site(settings).ok(),
            repository_host: None,
        }
    }

    fn account(&self, by: Asking<'_>, saving: bool) -> Result<ConnectionCheck, SourceError> {
        let sign_in = self.sign_in(by)?;
        let connection =
            match self.answer_with_sign_in::<Label>(by, sign_in, ME, Map::new(), Read::Source) {
                Ok(account) => self.connection_info(by.settings, &account)?,
                Err(error @ SourceError::Unauthenticated(_)) => {
                    self.replacement_account(by)?.ok_or(error)?
                }
                Err(error) => return Err(error),
            };
        let places = self.places(by)?;
        let destination_labels: BTreeMap<_, _> = places
            .into_iter()
            .map(|place| (place.id, place.name))
            .collect();
        let selected = selected_places(by.settings);
        if saving
            && selected
                .iter()
                .any(|place| !destination_labels.contains_key(*place))
        {
            return Err(SourceError::InvalidConfiguration(vec![
                FieldIssue::for_field(PLACES, "includes a place that this account cannot see"),
            ]));
        }
        let partitions = selected
            .iter()
            .map(|place| at_site(&connection.site, place))
            .collect();
        Ok(ConnectionCheck {
            connection,
            derived: DerivedConfiguration {
                partitions,
                discovery_scope: serde_json::to_string(&self.plain(by.settings))
                    .map_err(|_| malformed(ME, "unable to store the settings"))?,
                publication: DestinationRules {
                    destinations: destination_labels.keys().cloned().collect(),
                    destination_labels,
                    ..DestinationRules::default()
                },
            },
        })
    }

    fn choices(
        &self,
        by: Asking<'_>,
        _field: &str,
        typed: &str,
    ) -> Result<Vec<ChoiceOption>, SourceError> {
        let typed = typed.to_lowercase();
        Ok(self
            .places(by)?
            .into_iter()
            .filter(|place| {
                place.name.to_lowercase().contains(&typed)
                    || place.id.to_lowercase().contains(&typed)
            })
            .map(|place| ChoiceOption {
                value: place.id,
                label: place.name,
                description: None,
            })
            .collect())
    }

    fn list(
        &self,
        by: Asking<'_>,
        page: Option<&str>,
        _size: usize,
    ) -> Result<DiscoveryPage, SourceError> {
        let cursor: Cursor = page
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| malformed(LIST, "invalid continuation"))?
            .unwrap_or_default();
        let places = selected_places(by.settings);
        let place = places
            .get(cursor.place)
            .ok_or_else(|| malformed(LIST, "the continuation refers to a missing place"))?;
        let following = (cursor.place + 1 < places.len()).then(|| Cursor {
            place: cursor.place + 1,
            next: None,
        });
        let (issues, skipped, next) = match self.issue_page(by, place, cursor.next) {
            Ok(answer) => {
                let issues = answer
                    .items
                    .into_iter()
                    .map(|issue| self.issue(by.settings, issue, LIST))
                    .collect::<Result<Vec<_>, _>>()?;
                let next = answer
                    .next
                    .map(|next| Cursor {
                        place: cursor.place,
                        next: Some(next),
                    })
                    .or(following);
                (issues, Vec::new(), next)
            }
            Err(error @ (SourceError::NotFound(_) | SourceError::Forbidden(_))) => (
                Vec::new(),
                vec![SkippedPartition {
                    code: error.code().into(),
                    class: error.class(),
                    message: error.to_string(),
                    field: Some(PLACES.into()),
                    partition: at_site(&self.site(by.settings)?, place),
                }],
                following,
            ),
            Err(error) => return Err(error),
        };
        let next_cursor = next
            .map(|cursor| serde_json::to_string(&cursor))
            .transpose()
            .map_err(|_| malformed(LIST, "unable to store the continuation"))?;
        Ok(DiscoveryPage {
            issues,
            next_cursor,
            skipped,
        })
    }

    fn get(&self, by: Asking<'_>, which: Which<'_>) -> Result<FetchedIssue, SourceError> {
        let from = match which {
            Which::Known(reference) => {
                if reference.identity.id != at_site(&self.site(by.settings)?, &reference.locator) {
                    return Err(SourceError::NotFound(
                        "The issue belongs to a different installation.".into(),
                    ));
                }
                let issue = self.read_issue(by, &reference.locator)?;
                if issue.id != reference.locator {
                    return Err(malformed(GET, "returned a different issue"));
                }
                issue
            }
            Which::Named { place, text } => self.lookup(by, place, text)?,
        };
        let mut issue = self.issue(by.settings, from, GET)?;
        if let Some(duplicate) = &issue.duplicate_of
            && let Ok(target) = self.read_issue(by, &duplicate.locator)
            && target.id == duplicate.locator
        {
            let target = self.issue(by.settings, target, GET)?;
            issue.duplicate_of = Some(target.reference);
            issue.duplicate_of_url = Some(target.url);
        }
        Ok(issue.into())
    }

    fn create(&self, by: Asking<'_>, new: super::New<'_>) -> Result<ExternalIssue, SourceError> {
        let fence = new.fence.cloned().ok_or_else(|| {
            SourceError::NotSent("Publish from a reviewed ticket in ticketd.".into())
        })?;
        let input = creation_input(new.request, new.once);
        let not_sent = |cause| SourceError::PublicationNotSent(Box::new(cause));
        let sign_in = self.sign_in(by).map_err(not_sent)?;
        let source = self.clone();
        let until = new.until;
        let preflight = by.publication_preflight.cloned();
        let settings = by.settings.clone();
        let destination = new.request.destination.clone();
        let task = async move {
            let program = source.program(&sign_in, until).await.map_err(not_sent)?;
            let limit = Instant::now() + CALL_LIMIT;
            let deadline = until.map_or(limit, |d| d.min(limit));
            // The program may have restarted since the source preflight.
            // Check the account on the very session that will receive creation.
            let account = tokio::time::timeout_at(
                deadline.into(),
                check_account_for_publication(&program, preflight.as_ref()),
            )
            .await
            .map_err(|_| {
                SourceError::NotSent("Checking the publishing account timed out. Try again.".into())
            })?
            .map_err(not_sent)?;
            let preflight_failure = std::sync::Arc::new(std::sync::Mutex::new(None));
            let failure = preflight_failure.clone();
            let result = program
                .call_guarded_with_evidence(
                    CREATE,
                    input,
                    deadline,
                    move |tool, send| {
                        fence(Some((tool, &account.id)), send).map_err(|error| {
                            *failure
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
                            "Publication permission could not be confirmed.".into()
                        })
                    },
                    |answer| {
                        source
                            .confirmed_creation(&settings, &destination, answer)
                            .is_some()
                    },
                )
                .await;
            if let Err(Fault::NotSent(reason)) = &result {
                let cause = preflight_failure
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                return Err(cause.map_or_else(|| SourceError::NotSent(reason.clone()), not_sent));
            }
            let confirmed = match result {
                Ok(Answer::Withheld {
                    succeeded: true, ..
                }) => {
                    return Err(SourceError::PublicationConfirmedWithheld);
                }
                Ok(Answer::Result(answer)) => {
                    source.confirmed_creation(&settings, &destination, &answer)
                }
                _ => None,
            };
            confirmed.ok_or_else(|| {
                SourceError::Protocol(
                    "The program did not confirm whether it created the issue.".into(),
                )
            })
        };
        plugins::programs::wait(task)
            .map_err(|_| SourceError::Unavailable("The publication was interrupted.".into()))?
    }

    fn recent(
        &self,
        by: Asking<'_>,
        lost: &super::PublicationSearch,
    ) -> Result<super::PublicationCandidates, SourceError> {
        let mut matches = Vec::new();
        let mut page = None;
        for _ in 0..LOOKUP_PAGES {
            let answer = self.issue_page(by, &lost.request.destination, page)?;
            for issue in answer.items {
                let issue = self.issue(by.settings, issue, LIST)?;
                if issue.title == lost.request.title
                    || (!lost.request.body.is_empty() && issue.body == lost.request.body)
                {
                    matches.push(issue);
                }
            }
            page = answer.next;
            if page.is_none() {
                break;
            }
        }
        // A place listing cannot exclude an issue that was moved or edited.
        Ok(super::PublicationCandidates {
            matches,
            recent: vec![],
            complete: false,
        })
    }

    fn conversations<'a>(
        &'a self,
        by: Asking<'a>,
        references: &'a [&'a ExternalRef],
    ) -> Conversations<'a> {
        Box::new(
            references
                .iter()
                .map(move |reference| self.comments(by, reference)),
        )
    }
}

pub(super) async fn with_cancellation<T>(
    refresh: Option<super::RefreshControl>,
    task: impl Future<Output = Result<T, SourceError>>,
) -> Result<T, SourceError> {
    let canceled = async {
        match refresh {
            Some(refresh) => refresh.canceled().await,
            None => pending::<()>().await,
        }
    };
    tokio::select! {
        biased;
        () = canceled => Err(SourceError::RefreshCanceled),
        result = task => result,
    }
}

pub(super) fn start_error(error: StartError) -> SourceError {
    match error {
        StartError::NotApproved => SourceError::ExtensionLifecycle {
            failure: super::ExtensionLifecycleFailure::ApprovalRetired,
            message: error.to_string(),
            source: None,
        },
        StartError::Crashed => SourceError::ExtensionCrashLimit,
        StartError::Timeout
        | StartError::NotStarted(_)
        | StartError::CommandNotFound(_)
        | StartError::MissingServer => SourceError::NotSent(error.to_string()),
    }
}

pub(crate) async fn check_account(
    program: &Program,
) -> Result<crate::connector_setup::ProgramAccount, SourceError> {
    check_account_for_publication(program, None).await
}

async fn check_account_for_publication(
    program: &Program,
    preflight: Option<&super::publication::PublicationSend>,
) -> Result<crate::connector_setup::ProgramAccount, SourceError> {
    check_tools(&program.tools())?;
    let result = call_ticket_read(program, ME, Map::new(), preflight).await;
    let account: Label = decode(ME, result, Read::Source)?;
    valid_label(ME, &account)?;
    Ok(crate::connector_setup::ProgramAccount {
        id: account.id,
        name: account.name,
    })
}

fn decode<T: DeserializeOwned>(
    tool: &str,
    result: Result<Answer, Fault>,
    read: Read,
) -> Result<T, SourceError> {
    let answer = match result {
        Ok(Answer::Result(answer)) => answer,
        Ok(Answer::Withheld { reason, .. }) => return Err(malformed(tool, reason)),
        Err(Fault::Error { said, wait, .. }) => {
            return Err(read_failure(ReadFault::from_message(&said, wait), read));
        }
        Err(error @ (Fault::NotSent(_) | Fault::NoAnswer)) => {
            return Err(SourceError::Unavailable(error.to_string()));
        }
    };
    decode_answer(tool, &answer, read)
}

fn decode_answer<T: DeserializeOwned>(
    tool: &str,
    answer: &CallToolResult,
    read: Read,
) -> Result<T, SourceError> {
    if answer.is_error == Some(true) {
        return Err(read_failure(ReadFault::from_result(answer), read));
    }
    let text_value;
    let value = if let Some(object) = &answer.structured_content {
        object
    } else {
        let [part] = answer.content.as_slice() else {
            return Err(malformed(tool, "expected one JSON object"));
        };
        let text = part
            .as_text()
            .ok_or_else(|| malformed(tool, "expected JSON text"))?;
        text_value = serde_json::from_str(&text.text)
            .map_err(|_| malformed(tool, "expected one JSON object"))?;
        &text_value
    };
    if !value.is_object() {
        return Err(malformed(tool, "expected one JSON object"));
    }
    T::deserialize(value).map_err(|_| malformed(tool, "missing or invalid result fields"))
}

fn read_failure(fault: ReadFault, read: Read) -> SourceError {
    match fault {
        ReadFault::SignIn => {
            SourceError::Unauthenticated("The plugin's sign-in was refused.".into())
        }
        ReadFault::NotFound => {
            SourceError::NotFound("The plugin could not find the requested item.".into())
        }
        ReadFault::Refused => SourceError::Forbidden(
            "The plugin could not read the requested item with this sign-in.".into(),
        ),
        ReadFault::Wait { seconds } => SourceError::RateLimited {
            retry_after_secs: seconds,
        },
        ReadFault::Other => match read {
            Read::Source => {
                SourceError::Unavailable("The plugin failed to read the source.".into())
            }
            Read::Ticket => SourceError::Protocol("The plugin failed to read the issue.".into()),
        },
    }
}

fn malformed(tool: &str, detail: &str) -> SourceError {
    SourceError::Protocol(format!("{tool}: {detail}"))
}

fn valid_label(tool: &str, label: &Label) -> Result<(), SourceError> {
    nonempty(tool, "id", &label.id)?;
    nonempty(tool, "name", &label.name)
}

fn validate_places(places: &[Label]) -> Result<(), SourceError> {
    let mut seen = HashSet::new();
    for place in places {
        valid_label(LIST_PLACES, place)?;
        if !seen.insert(&place.id) {
            return Err(malformed(LIST_PLACES, "place IDs must be unique"));
        }
    }
    Ok(())
}

fn nonempty(tool: &str, field: &str, value: &str) -> Result<(), SourceError> {
    if value.trim().is_empty() || value.contains('\0') {
        return Err(malformed(tool, &format!("invalid {field}")));
    }
    Ok(())
}

fn timestamp(tool: &str, field: &str, value: &str) -> Result<String, SourceError> {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|time| time.to_utc().to_rfc3339())
        .map_err(|_| malformed(tool, &format!("{field} must be an RFC 3339 timestamp")))
}

fn check_url(tool: &str, text: &str) -> Result<(), SourceError> {
    if web_url(text).is_none() {
        return Err(malformed(tool, "url must be an HTTP or HTTPS address"));
    }
    Ok(())
}

fn web_url(text: &str) -> Option<url::Url> {
    let url = url::Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

pub(super) fn at_site(site: &str, id: &str) -> String {
    // Delimit independently encoded components so neither the address
    // path nor an opaque tracker ID can impersonate the other.
    format!(
        "{}/{}",
        utf8_percent_encode(site, NON_ALPHANUMERIC),
        utf8_percent_encode(id, NON_ALPHANUMERIC)
    )
}

fn installation_url(text: &str) -> Option<String> {
    let mut url = if text.contains("://") {
        web_url(text)?
    } else {
        let first = text.split('/').next()?;
        if !first.contains('.') || text.contains(char::is_whitespace) {
            return None;
        }
        web_url(&format!("https://{text}"))?
    };
    url.set_query(None);
    url.set_fragment(None);
    Some(url.as_str().trim_end_matches('/').to_owned())
}

fn form_field(key: &str, label: &str, help: Option<String>, kind: FieldKind) -> SchemaField {
    SchemaField {
        key: key.into(),
        label: label.into(),
        help,
        required: true,
        kind,
        placeholder: None,
        pattern: None,
        advanced: false,
        show_if: None,
    }
}

fn selected_places(settings: &ConfigValues) -> Vec<&str> {
    settings
        .get(PLACES)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

pub(super) struct ProgramSignIn {
    settings: BTreeMap<String, String>,
    secrets: BTreeMap<String, String>,
    connection: String,
    borrowed: Option<std::sync::Arc<super::connection::BorrowedProgramSignIn>>,
    source_current: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Cursor {
    place: usize,
    next: Option<Value>,
}

#[derive(Deserialize)]
struct Label {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

#[derive(Deserialize)]
struct IssuePage {
    items: Vec<Issue>,
    next: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Issue {
    id: String,
    place: String,
    name: String,
    title: String,
    body: Option<String>,
    author: Option<String>,
    url: String,
    state: String,
    created: String,
    updated: String,
    assignees: Option<Vec<String>>,
    labels: Option<Vec<String>>,
    duplicate_of: Option<String>,
    repository: Option<String>,
}

#[derive(Deserialize)]
struct Comment {
    id: String,
    author: Option<String>,
    body: String,
    url: Option<String>,
    created: String,
    updated: Option<String>,
}
