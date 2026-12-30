#![allow(clippy::unwrap_used)]

use super::*;
use crate::builtins::setup_fixture::*;
use serde_json::json;

#[tokio::test]
async fn notion_projects_its_verified_workspace_and_only_offers_reviewed_tools() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::NotionTools(
                json!({"type":"object", "properties":{"skill":{"type":"string"}}}),
            ),
            Response::NotionAccount,
        ],
        async |mcp, _, key| verify(mcp, key).await,
    )
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, "tools/call"]);
    let sign_in = result.unwrap();
    assert_eq!(sign_in.account.name, "Sample Person");
    assert_eq!(sign_in.account.workspace, "Sample Notion Workspace");
    assert_eq!(
        sign_in
            .tools
            .iter()
            .filter(|tool| ticketd_core::connector_setup::notion_tool(&tool.name).is_some())
            .map(|tool| (tool.name.as_str(), tool.kind))
            .collect::<Vec<_>>(),
        [
            ("notion-create-comment", ToolKind::Send),
            ("notion-search", ToolKind::Read)
        ]
    );
    assert_eq!(
        sign_in
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        [
            "notion-create-comment",
            "notion-get-async-task",
            "notion-search"
        ]
    );
    assert!(
        !serde_json::to_string(&sign_in)
            .unwrap()
            .contains("sample@example.test")
    );
}

#[tokio::test]
async fn notion_does_not_call_an_identity_tool_that_rejects_empty_input() {
    for schema in [
        json!({"type":"object","required":["workspace"]}),
        json!({"type":"object","minProperties":1}),
        json!({"type":"object","properties":{"skill":"malformed"}}),
    ] {
        let (result, requests) = fixture_with(
            &[
                Response::Initialize,
                Response::Initialized,
                Response::NotionTools(schema),
            ],
            async |mcp, _, key| verify(mcp, key).await,
        )
        .await;
        assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
        assert_eq!(result, Err(SignInError::UnexpectedReply));
    }
}

#[tokio::test]
async fn notion_does_not_repeat_an_identity_call_that_requests_input() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            Response::NotionTools(json!({"type":"object"})),
            Response::NotionIdentityInput,
        ],
        async |mcp, _, key| verify(mcp, key).await,
    )
    .await;
    assert_eq!(result, Err(SignInError::UnexpectedReply));
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, "tools/call"]);
}
