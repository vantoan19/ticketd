#![allow(clippy::unwrap_used)]

use super::*;
use crate::builtins::setup_fixture::*;
use serde_json::{Value, json};

#[tokio::test]
async fn notion_projects_its_verified_workspace_and_only_offers_reviewed_tools() {
    let (result, requests) = fixture_with(
        &[
            Response::Initialize,
            Response::Initialized,
            notion_tools(json!({"type":"object", "properties":{"skill":{"type":"string"}}})),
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
                notion_tools(schema),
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
            notion_tools(json!({"type":"object"})),
            Response::NotionIdentityInput,
        ],
        async |mcp, _, key| verify(mcp, key).await,
    )
    .await;
    assert_eq!(result, Err(SignInError::UnexpectedReply));
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, "tools/call"]);
}

fn notion_tools(identity_schema: Value) -> Response {
    Response::NotionTools(json!([
        {"name":"notion-get-self","inputSchema":identity_schema},
        {"name":"notion-get-async-task","inputSchema":{
            "type":"object","properties":{"task_id":{"type":"string"}},"required":["task_id"]
        }},
        {"name":"notion-search","inputSchema":{
            "type":"object","properties":{"query":{"type":"string"},"query_type":{"type":"string"}},
            "required":["query"]
        }},
        {"name":"notion-create-comment","inputSchema":{
            "type":"object","properties":{"page_id":{"type":"string"},"markdown":{"type":"string"}},
            "required":["page_id","markdown"]
        }},
        {"name":"notion-fetch","inputSchema":{"type":"object"}},
        {"name":"notion-get-comments","inputSchema":{
            "type":"object","properties":{"page_id":{"type":"string"}},"required":["page_id"]
        },"annotations":{"readOnlyHint":false}},
        {"name":"notion-delete-pages","inputSchema":{"type":"object"}},
        {"name":"notion-connector-search","inputSchema":{"type":"object"}}
    ]))
}

#[tokio::test]
async fn notion_refuses_sign_in_when_no_public_tool_has_a_usable_schema() {
    for include_probe in [true, false] {
        let mut tools = vec![
            json!({"name":"notion-get-self","inputSchema":{"type":"object"}}),
            json!({"name":"notion-search","inputSchema":{"type":"object"}}),
        ];
        if include_probe {
            tools.push(json!({"name":"notion-get-async-task","inputSchema":{
                "type":"object","properties":{"task_id":{"type":"string"}},"required":["task_id"]
            }}));
        }
        let (result, requests) = fixture_with(
            &[
                Response::Initialize,
                Response::Initialized,
                Response::NotionTools(json!(tools)),
            ],
            async |mcp, _, key| verify(mcp, key).await,
        )
        .await;
        assert_eq!(result, Err(SignInError::NoCompatibleTools));
        let failure = setup_mcp::check_browser(async { result })
            .await
            .unwrap_err();
        assert_eq!(
            failure.browser_sign_in_code(),
            "sign_in_no_compatible_tools"
        );
        assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
    }
}

#[tokio::test]
async fn notion_rejects_search_schemas_that_cannot_take_the_complete_internal_query() {
    let search = json!({"name":"notion-search","inputSchema":{"type":"object","properties":{
        "query":{"type":"string"}, "query_type":{"type":"string"}
    }}});
    let mut external_only = search.clone();
    external_only["inputSchema"]["properties"]["query_type"]["enum"] = json!(["external"]);
    let mut one_argument = search;
    one_argument["inputSchema"]["maxProperties"] = json!(1);
    for search in [external_only, one_argument] {
        let (result, requests) = fixture_with(
            &[
                Response::Initialize,
                Response::Initialized,
                Response::NotionTools(json!([
                    {"name":"notion-get-self","inputSchema":{"type":"object"}},
                    search
                ])),
            ],
            async |mcp, _, key| verify(mcp, key).await,
        )
        .await;
        assert_eq!(result, Err(SignInError::NoCompatibleTools));
        assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
    }
}

#[tokio::test]
async fn notion_requires_a_compatible_comparison_read_before_reviewing_page_updates() {
    let fetch = json!({"name":"notion-fetch", "inputSchema":{
        "type":"object","properties":{"id":{"type":"string"}},"required":["id"]
    }});
    let mut writes = fetch.clone();
    writes["annotations"] = json!({"readOnlyHint":false});
    let mut invalid = fetch.clone();
    invalid["inputSchema"]["required"] = json!(["id", "unrecognized"]);
    let mut compact_only = fetch.clone();
    compact_only["inputSchema"]["properties"]["id"]["maxLength"] = json!(32);
    for (comparison, other_tool, expected) in [
        (None, false, &[][..]),
        (Some(invalid), true, &["notion-get-comments"][..]),
        (Some(compact_only), false, &[][..]),
        (Some(writes), true, &["notion-get-comments"][..]),
        (
            Some(fetch),
            false,
            &["notion-fetch", "notion-update-page"][..],
        ),
    ] {
        let mut tools = vec![
            json!({"name":"notion-get-self","inputSchema":{"type":"object"}}),
            json!({"name":"notion-update-page","inputSchema":{"type":"object","properties":{
                "page_id":{"type":"string"}, "command":{"type":"string"},
                "content_updates":{"type":"array"},"allow_deleting_content":{"type":"boolean"}
            }}}),
        ];
        tools.extend(comparison);
        if other_tool {
            tools.push(json!({"name":"notion-get-comments","inputSchema":{
                "type":"object","properties":{"page_id":{"type":"string"}}
            }}));
        }
        let mut responses = vec![
            Response::Initialize,
            Response::Initialized,
            Response::NotionTools(json!(tools)),
        ];
        if !expected.is_empty() {
            responses.push(Response::NotionAccount);
        }
        let (result, requests) =
            fixture_with(&responses, async |mcp, _, key| verify(mcp, key).await).await;
        if expected.is_empty() {
            assert_eq!(result, Err(SignInError::NoCompatibleTools));
            assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
        } else {
            let sign_in = result.unwrap();
            assert_eq!(
                sign_in
                    .tools
                    .iter()
                    .map(|tool| tool.name.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, "tools/call"]);
        }
    }
}
