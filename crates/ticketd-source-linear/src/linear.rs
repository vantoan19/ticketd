use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Mutex, PoisonError},
};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use ticketd_source_sdk::{
    ChoiceOption, ConfigValues, ConnectionCheck, ConnectionInfo, Conversation,
    DerivedConfiguration, DestinationRules, DiscoveryPage, DiscoveryRequest, ErrorCode, Extension,
    ExtensionError, ExternalIssue, ExternalRef, FieldIssue, Publication, PublicationCandidates,
    PublicationSearch, PublishRequest, RequestContext, SourceDescription, StateCategory,
};
use uuid::Uuid;

use crate::{
    api::{Client, ConcurrentGraphql, Graphql, PAGE_SIZE, Page},
    model::{Comment, History, Id, Issue, Named, PROVIDER, Person, RelatedIssue, Relation, Team},
    publication,
};

pub(crate) struct Linear {
    description: SourceDescription,
    client: Client,
    viewer_ids: Mutex<HashMap<[u8; 32], Uuid>>,
}

impl Linear {
    pub(crate) fn new(description: SourceDescription) -> Result<Self, ExtensionError> {
        Ok(Self {
            description,
            client: Client::new()?,
            viewer_ids: Mutex::new(HashMap::new()),
        })
    }

    fn api_key(config: &ConfigValues) -> Result<&str, ExtensionError> {
        config
            .get("api_key")
            .and_then(Value::as_str)
            .filter(|key| !key.is_empty())
            .ok_or_else(|| {
                ExtensionError::new(
                    ErrorCode::Unauthenticated,
                    "a Linear personal API key is required",
                )
            })
    }

    fn api<'a>(
        &'a self,
        context: &'a RequestContext<'a>,
        config: &ConfigValues,
    ) -> Result<Graphql<'a>, ExtensionError> {
        let key = Self::api_key(config)?;
        self.client.with_key(context, key)
    }

    fn cached_viewer(&self, key_hash: &[u8; 32]) -> Option<Uuid> {
        self.viewer_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key_hash)
            .copied()
    }

    fn remember_viewer(&self, key_hash: [u8; 32], viewer_id: Uuid) {
        self.viewer_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key_hash, viewer_id);
    }
}

impl Extension for Linear {
    fn description(&self) -> SourceDescription {
        self.description.clone()
    }

    fn validate(
        &self,
        _context: &RequestContext<'_>,
        config: &ConfigValues,
    ) -> Result<Vec<FieldIssue>, ExtensionError> {
        Ok(self
            .description
            .descriptor
            .schema
            .validate(config)
            .err()
            .unwrap_or_default())
    }

    fn check_connection(
        &self,
        context: &RequestContext<'_>,
        config: &ConfigValues,
    ) -> Result<ConnectionCheck, ExtensionError> {
        let teams = selected_teams(config);
        let key_hash = sha256(Self::api_key(config)?.as_bytes());
        let api = self.api(context, config)?;
        let (connection, tracker_time, destination_labels): (
            LinearConnection,
            Option<String>,
            BTreeMap<String, String>,
        ) = if teams.is_empty() {
            let connection: LinearConnection = api.request("LinearConnection", json!({}), &[])?;
            let tracker_time = api
                .response_time()
                .map(|time| chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339());
            (connection, tracker_time, BTreeMap::new())
        } else {
            let concurrent = api.concurrent()?;
            let (conn_result, teams_result) = std::thread::scope(|scope| {
                let conn_client = concurrent.clone();
                let conn_handle = scope.spawn(move || {
                    conn_client.check_canceled()?;
                    conn_client.request::<LinearConnection>("LinearConnection", json!({}), &[])
                });
                let teams_result = concurrent.check_canceled().and_then(|()| {
                    concurrent.all::<Team>(
                        "LinearConfiguredTeams",
                        json!({"teams": &teams}),
                        &["teams"],
                    )
                });
                let conn_result = conn_handle.join().unwrap_or_else(|_| {
                    Err(ExtensionError::new(
                        ErrorCode::Protocol,
                        "a Linear connection check worker stopped",
                    ))
                });
                (conn_result, teams_result)
            });
            let (connection, time) = conn_result?;
            let (fetched_teams, pages) = teams_result?;
            api.record_completed(pages.saturating_add(1), time)?;
            let tracker_time =
                time.map(|time| chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339());
            let labels = fetched_teams
                .into_iter()
                .filter(|team| teams.contains(&team.id))
                .map(|team| (team.id.to_string(), format!("{} ({})", team.name, team.key)))
                .collect();
            (connection, tracker_time, labels)
        };
        self.remember_viewer(key_hash, connection.viewer.id);
        let destinations: Vec<_> = teams.iter().map(Uuid::to_string).collect();
        if destinations
            .iter()
            .any(|team| !destination_labels.contains_key(team))
        {
            return Err(ExtensionError::configuration(vec![FieldIssue::for_field(
                "team",
                "choose teams this Linear API key can read",
            )]));
        }
        let filters = Filters::read(config);
        let scope = if teams.is_empty()
            || (filters.assignee.is_none()
                && filters.labels.is_empty()
                && filters.project.is_none())
        {
            String::new()
        } else {
            json!([filters.assignee, filters.labels, filters.project]).to_string()
        };
        Ok(ConnectionCheck {
            connection: ConnectionInfo {
                account: connection.viewer.display_name,
                account_id: Some(connection.viewer.id.to_string()),
                site: connection.organization.id.to_string(),
                tracker_time,
                publication_requires_tracker_time: true,
            },
            derived: DerivedConfiguration {
                partitions: destinations.clone(),
                discovery_scope: scope,
                publication: DestinationRules {
                    destinations,
                    destination_labels,
                    case_insensitive: true,
                    validation: None,
                },
            },
        })
    }

    fn options(
        &self,
        context: &RequestContext<'_>,
        config: &ConfigValues,
        field: &str,
        query: &str,
    ) -> Result<Vec<ChoiceOption>, ExtensionError> {
        let api = self.api(context, config)?;
        let choices = if field == "team" {
            api.all::<Team>("LinearTeams", json!({}), &["teams"], None)?
                .into_iter()
                .map(|team| choice(team.id.to_string(), team.name, Some(team.key)))
                .collect()
        } else {
            let teams = selected_teams(config);
            if teams.is_empty() {
                return Ok(Vec::new());
            }
            match field {
                "labels" => names(api.all(
                    "LinearLabels",
                    json!({"teams": teams}),
                    &["issueLabels"],
                    None,
                )?),
                "project" | "assignee" => team_choices(&api, &teams, field)?,
                _ => {
                    return Err(ExtensionError::configuration(vec![FieldIssue::for_form(
                        "the Linear setting has no options",
                    )]));
                }
            }
        };
        let query = query.trim().to_lowercase();
        Ok(choices
            .into_iter()
            .filter(|option| {
                option.label.to_lowercase().contains(&query)
                    || option
                        .description
                        .as_ref()
                        .is_some_and(|description| description.to_lowercase().contains(&query))
                    || option.value.to_lowercase().contains(&query)
            })
            .collect())
    }

    fn discover(
        &self,
        context: &RequestContext<'_>,
        request: DiscoveryRequest<'_>,
    ) -> Result<DiscoveryPage, ExtensionError> {
        let teams = required_teams(request.config)?;
        let key_hash = sha256(Self::api_key(request.config)?.as_bytes());
        let api = self.api(context, request.config)?;
        context.progress(0, None)?;
        let filters = Filters::read(request.config);
        let filter = filters.graphql(self, key_hash, &api, &teams)?;
        let page: Page<Issue> = api.request(
            "LinearDiscover",
            json!({"filter": filter, "first": request.page_size.clamp(1, 250), "after": request.cursor}),
            &["issues"],
        )?;
        let next_cursor = page.next_cursor()?;
        if page
            .nodes
            .iter()
            .any(|issue| !teams.contains(&issue.team.id))
        {
            return Err(protocol("Linear returned an issue from an unselected team"));
        }
        let nodes: Vec<Issue> = page
            .nodes
            .into_iter()
            .filter(|issue| issue.trashed != Some(true))
            .collect();
        let followup_count = nodes.iter().filter(|issue| needs_followup(issue)).count();
        let issues = if followup_count <= 1 {
            nodes
                .into_iter()
                .map(|issue| external_issue(&api, issue))
                .collect::<Result<Vec<_>, _>>()?
        } else {
            const MAX_WORKERS: usize = 4;
            type DiscoverSlot = Mutex<Option<Result<(usize, ExternalIssue, u32), ExtensionError>>>;
            let concurrent = api.concurrent()?;
            let mut outputs: Vec<Option<ExternalIssue>> = vec![None; nodes.len()];
            let mut work: Vec<(usize, Issue)> = Vec::with_capacity(followup_count);
            for (index, mut issue) in nodes.into_iter().enumerate() {
                if needs_followup(&issue) {
                    work.push((index, issue));
                } else {
                    let labels = issue
                        .labels
                        .take()
                        .into_iter()
                        .flat_map(|labels| labels.nodes)
                        .map(|label| label.name)
                        .collect();
                    outputs[index] = Some(issue.into_external(labels, None));
                }
            }
            let total = work.len();
            let workers = total.min(MAX_WORKERS);
            let queue = Mutex::new(work.into_iter().enumerate());
            let failed = std::sync::atomic::AtomicBool::new(false);
            let results: Vec<DiscoverSlot> = (0..total).map(|_| Mutex::new(None)).collect();
            let run_worker = || {
                loop {
                    if failed.load(std::sync::atomic::Ordering::Acquire) {
                        break;
                    }
                    if concurrent.is_canceled() {
                        failed.store(true, std::sync::atomic::Ordering::Release);
                        break;
                    }
                    let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                    let Some((slot_index, (output_index, issue))) = next else {
                        break;
                    };
                    let outcome = external_issue_concurrent(&concurrent, issue)
                        .map(|(external, pages)| (output_index, external, pages));
                    if outcome.is_err() {
                        failed.store(true, std::sync::atomic::Ordering::Release);
                    }
                    *results[slot_index]
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(outcome);
                }
            };
            std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(workers.saturating_sub(1));
                for _ in 1..workers {
                    handles.push(scope.spawn(run_worker));
                }
                run_worker();
                for handle in handles {
                    if handle.join().is_err() {
                        return Err(ExtensionError::new(
                            ErrorCode::Protocol,
                            "a Linear discovery worker stopped",
                        ));
                    }
                }
                Ok::<_, ExtensionError>(())
            })?;
            let mut total_pages = 0_u32;
            let mut first_error: Option<ExtensionError> = None;
            let mut missing = false;
            for slot in results {
                match slot.into_inner().unwrap_or_else(PoisonError::into_inner) {
                    Some(Ok((output_index, external, pages))) => {
                        outputs[output_index] = Some(external);
                        total_pages = total_pages.saturating_add(pages);
                    }
                    Some(Err(error)) => {
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                    None => missing = true,
                }
            }
            if let Some(error) = first_error {
                return Err(error);
            }
            api.check_canceled()?;
            if missing {
                return Err(ExtensionError::new(
                    ErrorCode::Protocol,
                    "a Linear discovery lookup did not finish",
                ));
            }
            api.record_completed(total_pages, None)?;
            outputs.into_iter().flatten().collect()
        };
        Ok(DiscoveryPage {
            issues,
            next_cursor,
            skipped: Vec::new(),
        })
    }

    fn fetch(
        &self,
        context: &RequestContext<'_>,
        config: &ConfigValues,
        reference: &ExternalRef,
    ) -> Result<ExternalIssue, ExtensionError> {
        let id = issue_id(reference)?;
        let api = self.api(context, config)?;
        let issue: Issue = api.request("LinearFetch", json!({"id": id}), &["issue"])?;
        if issue.id != id {
            return Err(protocol("Linear returned a different issue"));
        }
        if issue.trashed == Some(true) {
            return Err(ExtensionError::new(
                ErrorCode::NotFound,
                "the Linear issue is in the trash",
            ));
        }
        external_issue(&api, issue)
    }

    fn publication(&self) -> Option<&dyn Publication> {
        Some(self)
    }

    fn conversation(
        &self,
        context: &RequestContext<'_>,
        config: &ConfigValues,
        reference: &ExternalRef,
    ) -> Result<Conversation, ExtensionError> {
        let id = issue_id(reference)?;
        let api = self.api(context, config)?;
        let concurrent = api.concurrent()?;
        let (comments_result, history_result) = std::thread::scope(|scope| {
            let comments_client = concurrent.clone();
            let comments_handle = scope.spawn(move || {
                comments_client.check_canceled()?;
                comments_client.all::<Comment>(
                    "LinearComments",
                    json!({"id": id}),
                    &["issue", "comments"],
                )
            });
            let history_result = concurrent.check_canceled().and_then(|()| {
                concurrent.all::<History>("LinearHistory", json!({"id": id}), &["issue", "history"])
            });
            let comments_result = comments_handle.join().unwrap_or_else(|_| {
                Err(ExtensionError::new(
                    ErrorCode::Protocol,
                    "a Linear conversation worker stopped",
                ))
            });
            (comments_result, history_result)
        });
        let (comments, comment_pages) = comments_result?;
        let (history, history_pages) = history_result?;
        api.record_completed(comment_pages.saturating_add(history_pages), None)?;
        Ok(Conversation {
            comments: comments.into_iter().map(Into::into).collect(),
            events: history.into_iter().flat_map(History::into_events).collect(),
        })
    }
}

impl Publication for Linear {
    fn publish(
        &self,
        context: &RequestContext<'_>,
        config: &ConfigValues,
        request: &PublishRequest,
    ) -> Result<ExternalIssue, ExtensionError> {
        let teams = selected_teams(config);
        if teams.is_empty() {
            return Err(ExtensionError::new(
                ErrorCode::NotSent,
                "choose a Linear team before publishing",
            ));
        }
        let api = self
            .api(context, config)
            .map_err(|error| ExtensionError::new(ErrorCode::NotSent, error.to_string()))?;
        publication::publish(&api, &teams, request)
    }

    fn locate(
        &self,
        context: &RequestContext<'_>,
        config: &ConfigValues,
        destination: &str,
        text: &str,
    ) -> Result<ExternalIssue, ExtensionError> {
        let api = self.api(context, config)?;
        let issue = publication::locate(&api, destination, text)?;
        external_issue(&api, issue)
    }

    fn find_published(
        &self,
        context: &RequestContext<'_>,
        config: &ConfigValues,
        search: &PublicationSearch,
    ) -> Result<PublicationCandidates, ExtensionError> {
        publication::find_published(&self.api(context, config)?, search)
    }
}

#[derive(Deserialize)]
struct LinearConnection {
    viewer: Person,
    organization: Id,
}

#[derive(Default)]
struct Filters<'a> {
    assignee: Option<&'a str>,
    labels: Vec<Uuid>,
    project: Option<Uuid>,
}

impl<'a> Filters<'a> {
    fn read(config: &'a ConfigValues) -> Self {
        let mut labels: Vec<_> = values(config, "labels").filter_map(parse_uuid).collect();
        labels.sort_unstable();
        labels.dedup();
        Self {
            assignee: values(config, "assignee").next(),
            labels,
            project: values(config, "project").next().and_then(parse_uuid),
        }
    }

    fn graphql(
        &self,
        linear: &Linear,
        key_hash: [u8; 32],
        api: &Graphql<'_>,
        teams: &[Uuid],
    ) -> Result<Value, ExtensionError> {
        let mut filter = json!({"team": {"id": {"in": teams}}});
        if let Some(assignee) = self.assignee {
            let id = if assignee == "me" {
                if let Some(cached) = linear.cached_viewer(&key_hash) {
                    cached
                } else {
                    let viewer_id = api.request::<Id>("LinearMe", json!({}), &["viewer"])?.id;
                    linear.remember_viewer(key_hash, viewer_id);
                    viewer_id
                }
            } else {
                parse_uuid(assignee).ok_or_else(|| invalid_uuid("assignee"))?
            };
            filter["assignee"] = json!({"id": {"eq": id}});
        }
        if !self.labels.is_empty() {
            filter["and"] = Value::Array(
                self.labels
                    .iter()
                    .map(|label| json!({"labels": {"some": {"id": {"eq": label}}}}))
                    .collect(),
            );
        }
        if let Some(project) = self.project {
            filter["project"] = json!({"id": {"eq": project}});
        }
        Ok(filter)
    }
}

fn choice(value: String, label: String, description: Option<String>) -> ChoiceOption {
    ChoiceOption {
        value,
        label,
        description,
    }
}

fn names(entries: Vec<Named>) -> Vec<ChoiceOption> {
    entries
        .into_iter()
        .map(|entry| choice(entry.id.to_string(), entry.name, None))
        .collect()
}

fn values<'a>(config: &'a ConfigValues, field: &str) -> impl Iterator<Item = &'a str> {
    config
        .get(field)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn parse_uuid(value: &str) -> Option<Uuid> {
    Uuid::parse_str(value).ok()
}

fn selected_teams(config: &ConfigValues) -> Vec<Uuid> {
    let mut teams: Vec<_> = values(config, "team").filter_map(parse_uuid).collect();
    teams.sort_unstable();
    teams.dedup();
    teams
}

fn required_teams(config: &ConfigValues) -> Result<Vec<Uuid>, ExtensionError> {
    let teams = selected_teams(config);
    if teams.is_empty() {
        return Err(invalid_uuid("team"));
    }
    Ok(teams)
}

fn team_choices(
    api: &Graphql<'_>,
    teams: &[Uuid],
    field: &str,
) -> Result<Vec<ChoiceOption>, ExtensionError> {
    let assignees = field == "assignee";
    let mut choices = Vec::new();
    if assignees {
        choices.push(choice(
            "me".into(),
            "Me".into(),
            Some("Connected Linear account".into()),
        ));
    }
    if teams.len() <= 1 {
        for team in teams {
            let variables = json!({"team": team});
            if assignees {
                choices.extend(
                    api.all::<Person>("LinearAssignees", variables, &["team", "members"], None)?
                        .into_iter()
                        .map(|person| choice(person.id.to_string(), person.display_name, None)),
                );
            } else {
                choices.extend(names(api.all(
                    "LinearProjects",
                    variables,
                    &["team", "projects"],
                    None,
                )?));
            }
        }
    } else {
        const MAX_WORKERS: usize = 4;
        type TeamChoicesSlot = Mutex<Option<Result<(Vec<ChoiceOption>, u32), ExtensionError>>>;
        let concurrent = api.concurrent()?;
        let workers = teams.len().min(MAX_WORKERS);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let failed = std::sync::atomic::AtomicBool::new(false);
        let results: Vec<TeamChoicesSlot> = (0..teams.len()).map(|_| Mutex::new(None)).collect();
        let run_worker = || {
            loop {
                if failed.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                if concurrent.is_canceled() {
                    failed.store(true, std::sync::atomic::Ordering::Release);
                    break;
                }
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(team) = teams.get(index) else {
                    break;
                };
                let variables = json!({"team": team});
                let outcome = if assignees {
                    concurrent
                        .all::<Person>("LinearAssignees", variables, &["team", "members"])
                        .map(|(people, pages)| {
                            (
                                people
                                    .into_iter()
                                    .map(|person| {
                                        choice(person.id.to_string(), person.display_name, None)
                                    })
                                    .collect(),
                                pages,
                            )
                        })
                } else {
                    concurrent
                        .all::<Named>("LinearProjects", variables, &["team", "projects"])
                        .map(|(projects, pages)| (names(projects), pages))
                };
                if outcome.is_err() {
                    failed.store(true, std::sync::atomic::Ordering::Release);
                }
                *results[index]
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(outcome);
            }
        };
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers.saturating_sub(1));
            for _ in 1..workers {
                handles.push(scope.spawn(run_worker));
            }
            run_worker();
            for handle in handles {
                if handle.join().is_err() {
                    return Err(ExtensionError::new(
                        ErrorCode::Protocol,
                        "a Linear options worker stopped",
                    ));
                }
            }
            Ok::<_, ExtensionError>(())
        })?;
        let mut fetched = Vec::with_capacity(teams.len());
        let mut first_error: Option<ExtensionError> = None;
        let mut missing = false;
        for slot in results {
            match slot.into_inner().unwrap_or_else(PoisonError::into_inner) {
                Some(Ok(entry)) => fetched.push(entry),
                Some(Err(error)) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
                None => missing = true,
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        api.check_canceled()?;
        if missing {
            return Err(ExtensionError::new(
                ErrorCode::Protocol,
                "a Linear options lookup did not finish",
            ));
        }
        let mut total_pages = 0_u32;
        for (team_items, pages) in fetched {
            choices.extend(team_items);
            total_pages = total_pages.saturating_add(pages);
        }
        api.record_completed(total_pages, None)?;
    }
    let mut seen = HashSet::new();
    choices.retain(|choice| seen.insert(choice.value.clone()));
    Ok(choices)
}

fn invalid_uuid(field: &str) -> ExtensionError {
    ExtensionError::configuration(vec![FieldIssue::for_field(field, "choose a Linear record")])
}

fn issue_id(reference: &ExternalRef) -> Result<Uuid, ExtensionError> {
    if reference.identity.provider != PROVIDER {
        return Err(protocol(
            "the issue reference belongs to a different provider",
        ));
    }
    parse_uuid(&reference.identity.id)
        .ok_or_else(|| protocol("the issue reference is missing its Linear UUID"))
}

fn needs_followup(issue: &Issue) -> bool {
    issue.state.category() == StateCategory::Duplicate
        || match &issue.labels {
            None => true,
            Some(labels) => !matches!(labels.next_cursor(), Ok(None)),
        }
}

fn external_issue(api: &Graphql<'_>, mut issue: Issue) -> Result<ExternalIssue, ExtensionError> {
    let id = issue.id;
    let labels = api
        .all::<Named>(
            "LinearIssueLabels",
            json!({"id": id}),
            &["issue", "labels"],
            issue.labels.take(),
        )?
        .into_iter()
        .map(|label| label.name)
        .collect();
    let duplicate = if issue.state.category() == StateCategory::Duplicate {
        canonical_issue(api, id)?
    } else {
        None
    };
    Ok(issue.into_external(labels, duplicate))
}

fn external_issue_concurrent(
    concurrent: &ConcurrentGraphql<'_>,
    mut issue: Issue,
) -> Result<(ExternalIssue, u32), ExtensionError> {
    let id = issue.id;
    let (label_nodes, label_pages) = concurrent_all_from::<Named>(
        concurrent,
        "LinearIssueLabels",
        json!({"id": id}),
        &["issue", "labels"],
        issue.labels.take(),
    )?;
    let labels = label_nodes.into_iter().map(|label| label.name).collect();
    let (duplicate, relation_pages) = if issue.state.category() == StateCategory::Duplicate {
        canonical_issue_concurrent(concurrent, id)?
    } else {
        (None, 0)
    };
    Ok((
        issue.into_external(labels, duplicate),
        label_pages.saturating_add(relation_pages),
    ))
}

fn concurrent_all_from<T: DeserializeOwned>(
    concurrent: &ConcurrentGraphql<'_>,
    operation: &str,
    mut variables: Value,
    path: &[&str],
    first: Option<Page<T>>,
) -> Result<(Vec<T>, u32), ExtensionError> {
    concurrent.check_canceled()?;
    variables["first"] = json!(PAGE_SIZE);
    let mut pages = 0_u32;
    let mut page = match first {
        Some(page) => page,
        None => {
            let (page, _) = concurrent.request::<Page<T>>(operation, variables.clone(), path)?;
            pages = pages.saturating_add(1);
            page
        }
    };
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    loop {
        concurrent.check_canceled()?;
        let cursor = page.next_cursor()?;
        items.append(&mut page.nodes);
        let Some(cursor) = cursor else {
            return Ok((items, pages));
        };
        if !seen.insert(cursor.clone()) {
            return Err(ExtensionError::new(
                ErrorCode::Protocol,
                "Linear repeated a continuation cursor",
            ));
        }
        variables["after"] = json!(cursor);
        let (next_page, _) = concurrent.request::<Page<T>>(operation, variables.clone(), path)?;
        pages = pages.saturating_add(1);
        page = next_page;
    }
}

fn canonical_issue(api: &Graphql<'_>, id: Uuid) -> Result<Option<RelatedIssue>, ExtensionError> {
    let relations: Vec<Relation> = match api.all(
        "LinearRelations",
        json!({"id": id}),
        &["issue", "relations"],
        None,
    ) {
        Ok(relations) => relations,
        // No accessible target is weaker evidence than withdrawing a duplicate.
        Err(error) if matches!(error.code(), ErrorCode::NotFound | ErrorCode::Forbidden) => {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    Ok(relations
        .into_iter()
        .find(|relation| {
            relation.kind == "duplicate"
                && relation.issue.id == id
                && relation.related_issue.id != id
        })
        .map(|relation| relation.related_issue))
}

fn canonical_issue_concurrent(
    concurrent: &ConcurrentGraphql<'_>,
    id: Uuid,
) -> Result<(Option<RelatedIssue>, u32), ExtensionError> {
    let (relations, pages) = match concurrent.all::<Relation>(
        "LinearRelations",
        json!({"id": id}),
        &["issue", "relations"],
    ) {
        Ok(result) => result,
        // No accessible target is weaker evidence than withdrawing a duplicate.
        Err(error) if matches!(error.code(), ErrorCode::NotFound | ErrorCode::Forbidden) => {
            return Ok((None, 0));
        }
        Err(error) => return Err(error),
    };
    let target = relations
        .into_iter()
        .find(|relation| {
            relation.kind == "duplicate"
                && relation.issue.id == id
                && relation.related_issue.id != id
        })
        .map(|relation| relation.related_issue);
    Ok((target, pages))
}

fn protocol(message: &str) -> ExtensionError {
    ExtensionError::new(ErrorCode::Protocol, message)
}

/// FIPS 180-4 SHA-256 digest used to key the in-memory viewer cache without retaining raw API keys.
fn sha256(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((input.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut w = [0_u32; 64];
        for (slot, chunk) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *slot = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for (&k, &word) in K.iter().zip(&w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut digest = [0_u8; 32];
    for (slot, word) in digest.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *slot = word.to_be_bytes();
    }
    digest
}

#[cfg(test)]
mod tests {
    use super::sha256;

    #[test]
    fn sha256_matches_nist_vector() {
        let hex: String = sha256(b"abc")
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
