#![allow(clippy::unwrap_used)]

use super::*;
use crate::builtins::setup_fixture::*;

#[tokio::test]
async fn atlassian_checks_sites_before_identity_and_excludes_unreviewed_tools() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::AtlassianTools,
            Response::AtlassianRead("getAccessibleAtlassianResources", r#"[{"id":"2a962466-22df-4b8d-a96e-cc6b91d74cde","url":"https://mori.atlassian.net"}]"#),
            Response::AtlassianRead("atlassianUserInfo", r#"{"account_id":"sample-id","name":"Sample Person","email":"sample@example.test"}"#),
        ],
        async |mcp, _, key| verify(mcp, key).await,
    )
    .await;
    assert_eq!(
        requests,
        [INITIALIZE, NOTIFY, LIST, "tools/call", "tools/call"]
    );
    let checked = result.unwrap();
    assert_eq!(checked.account.name, "Sample Person");
    assert_eq!(checked.account.workspace, "mori.atlassian.net");
    assert_eq!(
        checked
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        [
            "getAccessibleAtlassianResources",
            "getConfluenceContent",
            "getJiraIssue"
        ]
    );
    assert!(
        !serde_json::to_string(&checked)
            .unwrap()
            .contains("sample@example.test")
    );
}

#[tokio::test]
async fn atlassian_accepts_the_current_site_and_account_responses_without_a_display_name() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::AtlassianTools,
            Response::AtlassianRead("getAccessibleAtlassianResources", r#"{"data":{"resources":[{"cloudId":"2a962466-22df-4b8d-a96e-cc6b91d74cde","url":"https://mori.atlassian.net","products":[{"id":"jira","access":["read","search"]},{"id":"confluence","access":["read"]}]}]}}"#),
            Response::AtlassianRead("atlassianUserInfo", r#"{"data":{"accountId":"sample-id"}}"#),
        ],
        async |mcp, _, key| verify(mcp, key).await,
    ).await;
    assert_eq!(
        requests,
        [INITIALIZE, NOTIFY, LIST, "tools/call", "tools/call"]
    );
    let account = result.unwrap().account;
    assert_eq!(account.id, "sample-id");
    assert_eq!(account.name, "Atlassian account");
    assert_eq!(account.workspace, "mori.atlassian.net");
}

#[tokio::test]
async fn atlassian_organization_denial_fails_sign_in_before_requesting_identity() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::AtlassianTools,
            Response::AtlassianRead("getAccessibleAtlassianResources", r#"{"error":{"code":"organization_policy_denied","message":"Private explanation"}}"#),
        ],
        async |mcp, _, key| verify(mcp, key).await,
    )
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, "tools/call"]);
    assert_eq!(result, Err(SignInError::AdministratorApproval));
}

#[tokio::test]
async fn atlassian_withholds_edits_when_the_comparison_reads_are_unavailable() {
    use serde_json::json;

    for (jira_reads, jira_requires_extra_input, confluence_reads) in [
        (false, false, false),
        (true, true, true),
        (true, false, false),
        (true, false, true),
    ] {
        let string = json!({"type":"string"});
        let mut jira = json!({"name":"getJiraIssue","inputSchema":{"type":"object","properties":{
            "cloudId":string,"issueIdOrKey":string
        }},"annotations":{"readOnlyHint":jira_reads}});
        if jira_requires_extra_input {
            jira["inputSchema"]["properties"]["workspace"] = string.clone();
            jira["inputSchema"]["required"] = json!(["cloudId", "issueIdOrKey", "workspace"]);
        }
        let mut tools = vec![
            json!({"name":RESOURCES,"inputSchema":{"type":"object"}}),
            json!({"name":IDENTITY,"inputSchema":{"type":"object"}}),
            jira,
            json!({"name":"createJiraIssue","inputSchema":{"type":"object","properties":{
                "cloudId":string,"projectKey":string,"issueTypeName":string,"summary":string,"description":string
            }}}),
            json!({"name":"editJiraIssue","inputSchema":{"type":"object","properties":{
                "cloudId":string,"issueIdOrKey":string,"fields":{"type":"object"}
            }}}),
            json!({"name":"transitionJiraIssue","inputSchema":{"type":"object","properties":{
                "cloudId":string,"issueIdOrKey":string,"transition":{"type":"object"}
            }}}),
            json!({"name":"updateConfluenceContent","inputSchema":{"type":"object","properties":{
                "cloudId":string,"pageId":string,"version":{"type":"integer"},
                "contentUpdates":{"type":"array","items":{"type":"object","properties":{"old":string,"new":string}}}
            }}}),
        ];
        if confluence_reads {
            tools.push(
                json!({"name":"getConfluenceContent","inputSchema":{"type":"object","properties":{
                    "cloudId":string,"pageId":string
                }}}),
            );
        }
        let (result, requests) = fixture_with(
            &[
                Response::Initialize,
                Response::Initialized,
                Response::LinearLists(json!(tools)),
                Response::AtlassianRead(RESOURCES, r#"[{"id":"2a962466-22df-4b8d-a96e-cc6b91d74cde","url":"https://mori.atlassian.net"}]"#),
                Response::AtlassianRead(IDENTITY, r#"{"account_id":"sample-id","name":"Sample Person"}"#),
            ],
            async |mcp, _, key| verify(mcp, key).await,
        ).await;
        assert_eq!(
            requests,
            [INITIALIZE, NOTIFY, LIST, "tools/call", "tools/call"]
        );
        let sign_in = result.unwrap();
        let recorded = |name| sign_in.tools.iter().any(|tool| tool.name == name);
        assert!(recorded("createJiraIssue"));
        let can_compare_jira = jira_reads && !jira_requires_extra_input;
        assert_eq!(recorded("getJiraIssue"), can_compare_jira);
        assert_eq!(recorded("editJiraIssue"), can_compare_jira);
        assert_eq!(recorded("transitionJiraIssue"), can_compare_jira);
        assert_eq!(recorded("updateConfluenceContent"), confluence_reads);
    }
}
