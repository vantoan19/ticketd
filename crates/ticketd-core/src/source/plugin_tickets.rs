//! The ticket-only MCP tools of an approved program plugin.

mod checks;
pub use checks::check_ticket_reads;

use std::{
    collections::{BTreeMap, HashSet},
    future::{Future, pending},
    time::{Duration, Instant},
};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rmcp::model::Tool;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use crate::plugins::{
    self, Answer, ApprovedPlugin, Fault, Given, PluginRegistry, Program, Purpose, ServerEntry,
    StartError,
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

enum Read {
    Source,
    Ticket,
}

pub(crate) fn check_tools(tools: &[Tool]) -> Result<(), SourceError> {
    for (name, required, optional) in [
        (ME, &[][..], &[][..]),
        (LIST_PLACES, &[][..], &[][..]),
        (LIST, &["place"][..], &["page"][..]),
        (GET, &["id"][..], &[][..]),
        (COMMENTS, &["id"][..], &[][..]),
        (CREATE, &["place", "title", "body", "once"][..], &[][..]),
    ] {
        let Some(tool) = tools.iter().find(|tool| tool.name == name) else {
            if matches!(name, COMMENTS | CREATE) {
                continue;
            }
            return Err(SourceError::Protocol(format!(
                "The program must offer {name}."
            )));
        };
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
    }
    Ok(())
}

#[derive(Clone)]
pub(in crate::source) struct PluginSource {
    registry: PluginRegistry,
    pub(in crate::source) plugin: String,
    pub(in crate::source) revision: String,
    pub(in crate::source) generation: uuid::Uuid,
    pub(in crate::source) approval: String,
    pub(in crate::source) server: ServerEntry,
    pub(in crate::source) provider: String,
    pub(in crate::source) name: String,
    place: String,
}

impl PluginSource {
    pub(in crate::source) fn new(
        registry: PluginRegistry,
        plugin: &ApprovedPlugin,
    ) -> Option<Self> {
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
            provider: tickets.id.clone(),
            name: plugin.folder.display_name.clone(),
            place: tickets.place.clone(),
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

    pub(super) fn creation_tool(&self) -> Option<Tool> {
        let tools = self
            .registry
            .cached_program_tools(&self.plugin, &self.server.name, &self.revision)
            .ok()?;
        check_tools(&tools).ok()?;
        tools.into_iter().find(|tool| tool.name == CREATE)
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

    fn site(&self, settings: &ConfigValues) -> String {
        self.server
            .sign_in_fields
            .iter()
            .filter(|field| !field.secret)
            .filter_map(|field| settings.get(&field.key)?.as_str())
            .find_map(installation_url)
            .unwrap_or_default()
    }

    fn at_site(&self, settings: &ConfigValues, id: &str) -> String {
        let site = self.site(settings);
        // Delimit independently encoded components so neither the address
        // path nor an opaque tracker ID can impersonate the other.
        format!(
            "{}/{}",
            utf8_percent_encode(&site, NON_ALPHANUMERIC),
            utf8_percent_encode(id, NON_ALPHANUMERIC)
        )
    }

    fn reference(&self, settings: &ConfigValues, id: &str, place: &str) -> ExternalRef {
        ExternalRef {
            identity: ExternalIdentity {
                provider: self.provider.clone(),
                id: self.at_site(settings, id),
            },
            locator: id.to_owned(),
            partition: self.at_site(settings, place),
        }
    }

    pub(super) fn sign_in(&self, by: Asking<'_>) -> Result<ProgramSignIn, SourceError> {
        if !by.connection.plugin_owner_matches(&self.plugin) {
            return Err(SourceError::Unavailable(
                "This plugin cannot verify ownership of the saved connection. Remove it and connect again in Ticket sources.".into(),
            ));
        }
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
        let secrets = by
            .connection
            .keys()?
            .iter()
            .map(|(field, key)| (field.clone(), key.expose().to_owned()))
            .collect();
        Ok(ProgramSignIn {
            settings,
            secrets,
            connection: by.connection.id.clone().unwrap_or_default(),
            source_current: by.connection.program_binding(),
        })
    }

    pub(super) async fn program(
        &self,
        sign_in: &ProgramSignIn,
        until: Option<Instant>,
    ) -> Result<Program, SourceError> {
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
        let source = self.clone();
        let refresh = by.refresh.cloned();
        let task = async move {
            let program = source.program(&sign_in, None).await?;
            let result = program
                .call_checked(tool, input, Instant::now() + CALL_LIMIT, move |live| {
                    if live.name == tool {
                        Ok(())
                    } else {
                        Err("The ticket tool changed.".into())
                    }
                })
                .await;
            decode(tool, result, read)
        };
        plugins::programs::wait(with_cancellation(refresh, task))
            .map_err(|_| SourceError::Unavailable("The plugin runtime is unavailable.".into()))?
    }

    fn places(&self, by: Asking<'_>) -> Result<Vec<Label>, SourceError> {
        let items: Items<Label> = self.answer(by, LIST_PLACES, Map::new(), Read::Source)?;
        let mut seen = HashSet::new();
        for place in &items.items {
            nonempty(LIST_PLACES, "id", &place.id)?;
            nonempty(LIST_PLACES, "name", &place.name)?;
            if !seen.insert(&place.id) {
                return Err(malformed(LIST_PLACES, "place IDs must be unique"));
            }
        }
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
        let (reference, duplicate_of) = (
            self.reference(settings, &from.id, &from.place),
            from.duplicate_of
                .as_deref()
                .filter(|id| !id.is_empty() && *id != from.id)
                .map(|id| self.reference(settings, id, &from.place)),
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

    fn comments(
        &self,
        by: Asking<'_>,
        reference: &ExternalRef,
    ) -> Result<Conversation, SourceError> {
        if reference.identity.id != self.at_site(by.settings, &reference.locator) {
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
        let tools = self
            .registry
            .cached_program_tools(&self.plugin, &self.server.name, &self.revision)
            .unwrap_or_default();
        let mut capabilities = vec![Capability::Discover, Capability::Fetch];
        if tools.iter().any(|tool| tool.name == CREATE) && check_tools(&tools).is_ok() {
            capabilities.push(Capability::Publish);
        }
        if tools.iter().any(|tool| tool.name == COMMENTS) {
            capabilities.push(Capability::Comments);
        }
        Facts {
            description: SourceDescription {
                descriptor: SourceDescriptor {
                    provider: self.provider.clone(),
                    name: self.name.clone(),
                    contract_version: super::CONTRACT_VERSION,
                    capabilities,
                    schema: ConfigSchema { fields },
                },
                presentation: SourcePresentation {
                    hosts: self.server.hosts.clone(),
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
            site: Some(self.site(settings)),
            repository_host: None,
        }
    }

    fn account(&self, by: Asking<'_>, saving: bool) -> Result<ConnectionCheck, SourceError> {
        let account: Label = self.answer(by, ME, Map::new(), Read::Source)?;
        nonempty(ME, "id", &account.id)?;
        nonempty(ME, "name", &account.name)?;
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
        Ok(ConnectionCheck {
            connection: ConnectionInfo {
                account: account.name,
                account_id: Some(account.id),
                site: self.site(by.settings),
                tracker_time: None,
                publication_requires_tracker_time: false,
            },
            derived: DerivedConfiguration {
                partitions: selected
                    .iter()
                    .map(|place| self.at_site(by.settings, place))
                    .collect(),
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
                    partition: self.at_site(by.settings, place),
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
                if reference.identity.id != self.at_site(by.settings, &reference.locator) {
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
        let sign_in = self.sign_in(by)?;
        let source = self.clone();
        let until = new.until;
        let task = async move {
            let program = source.program(&sign_in, until).await.map_err(|_| {
                SourceError::NotSent(
                    "The ticket source could not start or verify its tools.".into(),
                )
            })?;
            let limit = Instant::now() + CALL_LIMIT;
            let deadline = until.map_or(limit, |d| d.min(limit));
            // The program may have restarted since the source preflight.
            // Check the account on the very session that will receive creation.
            let account = tokio::time::timeout_at(deadline.into(), check_account(&program))
                .await
                .ok()
                .and_then(Result::ok)
                .ok_or_else(|| {
                    SourceError::NotSent(
                        "The program could not verify the publishing account.".into(),
                    )
                })?;
            let result = program
                .call_guarded(CREATE, input, deadline, move |tool, send| {
                    fence(Some((tool, &account.id)), send).map_err(|error| error.to_string())
                })
                .await;
            if matches!(result, Err(Fault::NotSent(_))) {
                return Err(SourceError::NotSent(
                    "The program, issue tool or publication permission changed before sending."
                        .into(),
                ));
            }
            // Status text, error marks and refusals prove nothing about delivery.
            decode::<Issue>(CREATE, result, Read::Ticket).map_err(|_| {
                SourceError::Protocol(
                    "The program did not confirm whether it created the issue.".into(),
                )
            })
        };
        let issue = plugins::programs::wait(task)
            .map_err(|_| SourceError::Unavailable("The publication was interrupted.".into()))??;
        if issue.place != new.request.destination {
            return Err(malformed(
                CREATE,
                "the issue belongs to another destination",
            ));
        }
        self.issue(by.settings, issue, CREATE)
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
        StartError::Timeout | StartError::NotStarted(_) | StartError::MissingServer => {
            SourceError::NotSent(error.to_string())
        }
    }
}

pub(crate) async fn check_account(
    program: &Program,
) -> Result<crate::connector_setup::ProgramAccount, SourceError> {
    check_tools(&program.tools())?;
    let result = program.call(ME, Map::new(), CALL_LIMIT).await;
    let account: Label = decode(ME, result, Read::Source)?;
    nonempty(ME, "id", &account.id)?;
    nonempty(ME, "name", &account.name)?;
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
        Err(Fault::Error { said, wait, .. }) => return Err(marked(&said, wait, read)),
        Err(error @ (Fault::NotSent(_) | Fault::NoAnswer)) => {
            return Err(SourceError::Unavailable(error.to_string()));
        }
    };
    if answer.is_error == Some(true) {
        return Err(marked(
            answer
                .content
                .iter()
                .find_map(|part| part.as_text().map(|part| part.text.as_str()))
                .unwrap_or_default(),
            None,
            read,
        ));
    }
    let value = if let Some(object) = answer.structured_content {
        object
    } else {
        let [part] = answer.content.as_slice() else {
            return Err(malformed(tool, "expected one JSON object"));
        };
        let text = part
            .as_text()
            .ok_or_else(|| malformed(tool, "expected JSON text"))?;
        serde_json::from_str(&text.text).map_err(|_| malformed(tool, "expected one JSON object"))?
    };
    if !value.is_object() {
        return Err(malformed(tool, "expected one JSON object"));
    }
    serde_json::from_value(value).map_err(|_| malformed(tool, "missing or invalid result fields"))
}

fn marked(said: &str, wait: Option<Duration>, read: Read) -> SourceError {
    // Keep service text out of persisted errors and logs. The mark is the
    // protocol, and a program can put account or ticket content after it.
    let mark = said
        .trim_start()
        .strip_prefix('[')
        .and_then(|said| said.split_once(']'))
        .map(|(mark, _)| mark);
    match mark {
        Some("sign in") => SourceError::Unauthenticated("The plugin's sign-in was refused.".into()),
        Some("not found") => {
            SourceError::NotFound("The plugin could not find the requested item.".into())
        }
        Some("refused") => SourceError::Forbidden(
            "The plugin could not read the requested item with this sign-in.".into(),
        ),
        Some(mark) if mark.starts_with("wait ") => SourceError::RateLimited {
            retry_after_secs: mark
                .strip_prefix("wait ")
                .and_then(|seconds| seconds.parse().ok()),
        },
        _ => match (wait, read) {
            (Some(wait), _) => SourceError::RateLimited {
                retry_after_secs: Some(wait.as_secs()),
            },
            (None, Read::Source) => {
                SourceError::Unavailable("The plugin failed to read the source.".into())
            }
            (None, Read::Ticket) => {
                SourceError::Protocol("The plugin failed to read the issue.".into())
            }
        },
    }
}

fn malformed(tool: &str, detail: &str) -> SourceError {
    SourceError::Protocol(format!("{tool}: {detail}"))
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
