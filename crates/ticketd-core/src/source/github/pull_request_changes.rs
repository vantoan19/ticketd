use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use serde::{Deserialize, de::DeserializeOwned};

use crate::{
    ChatFileDiff, ChatFileDiffKind, GitChanges, GithubPullRequest, PullRequestChanges,
    chats::{
        files::{ChatDiffLineKind, GitChangeFile, read_patch},
        turn_changes::{ComparisonChoice, from_git},
    },
};

use super::{GithubSource, SourceError, api::Operation, classify, next_link};

const PAGE_SIZE: usize = 50;
const MAX_PAGES: usize = 5;
const PATCH_BUDGET: usize = 4 * 1024 * 1024;
const WHOLE: &str = "pull_request";

#[derive(Deserialize, PartialEq, Eq)]
struct PullRequest {
    base: Revision,
    head: Revision,
    commits: usize,
    changed_files: usize,
}

#[derive(Deserialize, PartialEq, Eq)]
struct Revision {
    sha: String,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
    commit: CommitMessage,
}

#[derive(Deserialize)]
struct CommitMessage {
    message: String,
}

#[derive(Deserialize)]
struct File {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    additions: usize,
    deletions: usize,
    patch: Option<String>,
}

#[derive(Deserialize)]
struct CommitFiles {
    sha: String,
    files: Vec<File>,
}

impl GithubSource {
    pub(crate) fn read_pull_request_changes(
        &self,
        key: &GithubPullRequest,
        commit: Option<&str>,
    ) -> Result<PullRequestChanges, SourceError> {
        if !key.is_valid() || commit.is_some_and(|id| !valid_sha(id)) {
            return Err(SourceError::Rejected(
                "This pull request comparison is invalid.".into(),
            ));
        }

        let deadline = Instant::now() + Duration::from_secs(30);
        let repo = format!("{}/repos/{}", self.api_url, key.repository);
        let pull = format!("{repo}/pulls/{}", key.number);
        let (revision, _): (PullRequest, _) = self.change_response(&pull, deadline)?;
        let (commits, capped) = read_pages(|page| {
            self.change_response::<Vec<Commit>>(
                &page_url(&format!("{pull}/commits"), page),
                deadline,
            )
        })?;
        let mut choices = vec![ComparisonChoice {
            id: WHOLE.into(),
            label: "Whole pull request".into(),
        }];
        let mut seen_commits = HashSet::new();
        for commit in commits {
            if !valid_sha(&commit.sha) || !seen_commits.insert(commit.sha.clone()) {
                continue;
            }
            let subject: String = commit
                .commit
                .message
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(160)
                .collect();
            choices.push(ComparisonChoice {
                label: format!("{} {subject}", &commit.sha[..7])
                    .trim_end()
                    .to_owned(),
                id: commit.sha,
            });
        }
        let commits_incomplete = capped || seen_commits.len() != revision.commits;

        let (files, capped) = if let Some(id) = commit {
            if !seen_commits.contains(id) {
                return Err(SourceError::NotFound(
                    "This commit is no longer available in the pull request.".into(),
                ));
            }
            let endpoint = format!("{repo}/commits/{id}");
            read_pages(|page| {
                let (result, next): (CommitFiles, _) =
                    self.change_response(&page_url(&endpoint, page), deadline)?;
                if result.sha != id {
                    return Err(invalid_response());
                }
                Ok((result.files, next))
            })?
        } else {
            let endpoint = format!("{pull}/files");
            read_pages(|page| self.change_response(&page_url(&endpoint, page), deadline))?
        };
        let (current, _): (PullRequest, _) = self.change_response(&pull, deadline)?;
        if current != revision {
            return Err(SourceError::Unavailable(
                "The pull request changed while it was loading. Try again.".into(),
            ));
        }

        let mut changes = GitChanges {
            files: Vec::new(),
            incomplete: capped || (commit.is_none() && files.len() != revision.changed_files),
        };
        let mut seen = HashSet::new();
        let mut remaining = PATCH_BUDGET;
        for file in files {
            if file.filename.is_empty() || !seen.insert(file.filename.clone()) {
                changes.incomplete = true;
                continue;
            }
            let diff = file.patch.as_ref().and_then(|patch| {
                remaining = remaining.checked_sub(patch.len())?;
                complete_patch(&file, patch)
            });
            changes.incomplete |= diff.is_none();
            changes.files.push(GitChangeFile {
                path: file.filename,
                from: (file.status == "renamed")
                    .then_some(file.previous_filename)
                    .flatten(),
                change: match file.status.as_str() {
                    "added" => Some(ChatFileDiffKind::Added),
                    "removed" => Some(ChatFileDiffKind::Deleted),
                    _ => None,
                },
                pictures: None,
                diff,
            });
        }
        Ok(PullRequestChanges {
            changes: from_git(changes, "")
                .with_comparisons(commit.unwrap_or(WHOLE).to_owned(), choices),
            commits_incomplete,
        })
    }

    fn change_response<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        deadline: Instant,
    ) -> Result<(T, bool), SourceError> {
        let response = self.raw_request(Operation::Read, endpoint, None, Some(deadline))?;
        let response = classify(response, "the pull request changes").map_err(|error| match error {
            SourceError::Forbidden(_) => SourceError::Forbidden(
                "GitHub denied access to these changes. Use an account with access to the repository.".into(),
            ),
            other => other,
        })?;
        let next = response.header("link").and_then(next_link).is_some();
        let data = serde_json::from_slice(&response.body).map_err(|_| invalid_response())?;
        Ok((data, next))
    }
}

fn valid_sha(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn page_url(endpoint: &str, page: usize) -> String {
    // Only the presence of a next link is used. Its destination is never requested.
    format!("{endpoint}?per_page={PAGE_SIZE}&page={page}")
}

fn read_pages<T>(
    mut read: impl FnMut(usize) -> Result<(Vec<T>, bool), SourceError>,
) -> Result<(Vec<T>, bool), SourceError> {
    let mut result = Vec::new();
    for page in 1..=MAX_PAGES {
        let (items, next) = read(page)?;
        if items.len() > PAGE_SIZE {
            result.extend(items.into_iter().take(PAGE_SIZE));
            return Ok((result, true));
        }
        result.extend(items);
        if !next {
            return Ok((result, false));
        }
    }
    Ok((result, true))
}

fn invalid_response() -> SourceError {
    SourceError::Protocol(
        "GitHub returned incomplete pull request data. Open the pull request on GitHub.".into(),
    )
}

fn complete_patch(file: &File, patch: &str) -> Option<ChatFileDiff> {
    let diff = read_patch(&file.filename, patch).ok()?;
    let (mut additions, mut deletions) = (0, 0);
    for hunk in &diff.hunks {
        let (mut old, mut new) = (0, 0);
        for line in &hunk.lines {
            match line.kind {
                ChatDiffLineKind::Add => {
                    additions += 1;
                    new += 1;
                }
                ChatDiffLineKind::Remove => {
                    deletions += 1;
                    old += 1;
                }
                ChatDiffLineKind::Context => {
                    old += 1;
                    new += 1;
                }
            }
        }
        if old != hunk.old_count || new != hunk.new_count {
            return None;
        }
    }
    (additions == file.additions && deletions == file.deletions).then_some(diff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::github::{
        DEFAULT_API_URL,
        api::Api,
        credentials::Secret,
        transport::{HttpRequest, HttpResponse, Method, TransportError},
    };
    use serde_json::{Value, json};

    const BASE: &str = "493efe4c67b1908bdc69f19a856e61f1587303e8";
    const COMMIT: &str = "04b385b3a56c1ff6a202fe1cf8f02e147d6b08c9";
    const PULL: &str = "https://api.github.com/repos/acme/widgets/pulls/42";

    fn key() -> GithubPullRequest {
        GithubPullRequest::from_url("https://github.com/acme/widgets/pull/42").unwrap()
    }

    fn fixture(
        transport: impl Fn(&HttpRequest) -> Result<HttpResponse, TransportError> + Send + Sync + 'static,
    ) -> GithubSource {
        GithubSource::using_api(
            DEFAULT_API_URL.into(),
            Api::new(
                |host, account, _| {
                    assert_eq!(host, "github.com");
                    assert_eq!(account, Some("reviewer"));
                    Ok(Secret::new("fixture-token"))
                },
                transport,
            ),
        )
        .pull_request_credential(Some("reviewer"))
        .unwrap()
        .0
    }

    fn reply(status: u16, body: Value) -> HttpResponse {
        HttpResponse {
            status,
            body: serde_json::to_vec(&body).unwrap(),
            ..Default::default()
        }
    }

    #[test]
    fn reads_the_pr_and_only_its_commits_and_discloses_missing_patch_coverage() {
        let github = fixture(|request| {
            assert_eq!(request.method, Method::Get);
            assert!(request.body.is_none());
            let body = match request.url.as_str() {
                PULL => {
                    json!({ "base": { "sha": BASE }, "head": { "sha": COMMIT }, "commits": 2, "changed_files": 3 })
                }
                "https://api.github.com/repos/acme/widgets/pulls/42/commits?per_page=50&page=1" => {
                    json!([
                        { "sha": COMMIT, "commit": { "message": "Add audit note\n\nReviewed locally." } },
                    ])
                }
                "https://api.github.com/repos/acme/widgets/pulls/42/files?per_page=50&page=1" => {
                    let mut response = reply(
                        200,
                        json!([
                            { "filename": "src/index.ts", "status": "modified", "additions": 1, "deletions": 1, "patch": "@@ -18,2 +18,2 @@\n export const version = 3;\n-export const audit = false;\n+export const audit = true;" },
                        ]),
                    );
                    response.headers.insert(
                        "link".into(),
                        "<https://example.test/redirect>; rel=\"next\"".into(),
                    );
                    return Ok(response);
                }
                "https://api.github.com/repos/acme/widgets/pulls/42/files?per_page=50&page=2" => {
                    json!([
                        { "filename": "audit.md", "status": "renamed", "previous_filename": "notes.md", "additions": 2, "deletions": 0, "patch": "@@ -0,0 +1,2 @@\n+# Audit" },
                    ])
                }
                "https://api.github.com/repos/acme/widgets/commits/04b385b3a56c1ff6a202fe1cf8f02e147d6b08c9?per_page=50&page=1" =>
                {
                    json!({
                        "sha": COMMIT, "files": [
                            { "filename": "audit.md", "status": "added", "additions": 1, "deletions": 0, "patch": "@@ -0,0 +1 @@\n+# Audit\n\\ No newline at end of file" },
                        ],
                    })
                }
                _ => panic!("unexpected endpoint {}", request.url),
            };
            Ok(reply(200, body))
        });

        let full =
            serde_json::to_value(github.read_pull_request_changes(&key(), None).unwrap()).unwrap();
        assert_eq!(full["commits_incomplete"], true);
        assert_eq!(full["changes"]["selected"], WHOLE);
        assert_eq!(
            full["changes"]["choices"][1]["label"],
            "04b385b Add audit note"
        );
        assert_eq!(full["changes"]["incomplete"], true);
        let files = full["changes"]["files"].as_array().unwrap();
        let rename = files
            .iter()
            .find(|file| file["path"] == "audit.md")
            .unwrap();
        assert_eq!(rename["from"], "notes.md");
        assert_eq!(rename["incomplete"], true);
        assert_eq!(rename["diffs"], json!([]));
        let source = files
            .iter()
            .find(|file| file["path"] == "src/index.ts")
            .unwrap();
        assert_eq!(
            source["diffs"][0]["hunks"][0]["lines"][2]["text"],
            "export const audit = true;"
        );

        let selected = serde_json::to_value(
            github
                .read_pull_request_changes(&key(), Some(COMMIT))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(selected["changes"]["incomplete"], false);
        assert_eq!(selected["changes"]["selected"], COMMIT);
        assert_eq!(selected["changes"]["files"].as_array().unwrap().len(), 1);
        assert_eq!(
            selected["changes"]["files"][0]["diffs"][0]["hunks"][0]["lines"][0]["no_newline"],
            true
        );
        assert!(matches!(
            github.read_pull_request_changes(&key(), Some(BASE)),
            Err(SourceError::NotFound(_))
        ));
    }

    #[test]
    fn refuses_unsafe_targets_and_keeps_authentication_and_access_errors_distinct() {
        let github = fixture(|request| {
            assert_eq!(request.url, PULL);
            Ok(reply(
                403,
                json!({ "message": "Resource not accessible by integration" }),
            ))
        });
        let spoofed = GithubPullRequest {
            repository: "acme/widgets?redirect=https://example.test".into(),
            number: 42,
        };
        assert!(matches!(
            github.read_pull_request_changes(&spoofed, None),
            Err(SourceError::Rejected(_))
        ));
        assert!(matches!(
            github.read_pull_request_changes(&key(), Some("--help")),
            Err(SourceError::Rejected(_))
        ));
        assert!(matches!(
            github.read_pull_request_changes(&key(), None),
            Err(SourceError::Forbidden(_))
        ));
        let signed_out = GithubSource::using_api(
            DEFAULT_API_URL.into(),
            Api::new(
                |_, _, _| Err(SourceError::Unauthenticated("Sign in through gh".into())),
                |_: &HttpRequest| panic!("a signed-out read attempted a GitHub request"),
            ),
        );
        assert!(matches!(
            signed_out.pull_request_credential(None),
            Err(SourceError::Unauthenticated(_))
        ));
    }

    #[test]
    fn ticket_read_is_bound_to_the_saved_pull_request_evidence() {
        use crate::{EvidenceInput, EvidenceKind, PullRequestChangesSource, Workspace};

        let directory = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("work.sqlite3")).unwrap();
        let ticket = workspace.create_ticket("Audit changes").unwrap();
        let other = workspace.create_ticket("Unrelated changes").unwrap();
        let evidence = workspace
            .add_evidence(
                &ticket.reference,
                EvidenceInput {
                    kind: EvidenceKind::PullRequest,
                    name: "Audit changes".into(),
                    value: "https://github.com/acme/widgets/pull/42/files".into(),
                    editing_agent: None,
                },
            )
            .unwrap();
        let source = |id| PullRequestChangesSource::Ticket {
            id,
            evidence_id: evidence.id.clone(),
        };

        assert!(
            workspace
                .prepare_pull_request_changes(source(ticket.id.clone()), key())
                .is_ok()
        );
        assert!(
            workspace
                .prepare_pull_request_changes(source(other.id), key())
                .is_err()
        );
        let different = GithubPullRequest {
            number: 43,
            ..key()
        };
        assert!(
            workspace
                .prepare_pull_request_changes(source(ticket.id), different)
                .is_err()
        );
    }
}
