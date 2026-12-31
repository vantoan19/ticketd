#![allow(clippy::unwrap_used)]

use super::*;
use crate::builtins::setup_fixture::*;

async fn fixture(responses: &[Response]) -> (Result<SignIn, SignInError>, Vec<String>) {
    fixture_with(responses, check).await
}

#[tokio::test]
async fn checks_the_mcp_tool_inventory_and_projects_the_linear_account() {
    let (result, requests) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::Tools,
        Response::Viewer,
    ])
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, ACCOUNT]);
    let sign_in = result.unwrap();
    assert_eq!(sign_in.account.name, "Riley Hart");
    assert_eq!(sign_in.account.workspace, "Sunset Studio");
    assert_eq!(sign_in.tools[0].name, "list_issues");
    assert_eq!(sign_in.tools[0].kind, ToolKind::Read);
    assert_eq!(sign_in.tools[0].input, json!({"type": "object"}));
    assert_eq!(sign_in.tools[1].name, "new_tool");
    assert_eq!(sign_in.tools[1].kind, ToolKind::Change);
}

#[tokio::test]
async fn recognizes_only_the_reviewed_linear_list_names() {
    let view_schema = json!({
        "type": "object",
        "properties": {"view": {"oneOf": [{
            "type": "object",
            "properties": {"type": {"type": "string", "const": "All"}},
            "required": ["type"]
        }]}},
        "required": ["view"]
    });
    let (result, _) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::LinearLists(json!([
            {"name": "ListIssues", "inputSchema": view_schema},
            {"name": "ListProjects", "inputSchema": view_schema},
            {"name": "ListTeams", "inputSchema": {"type": "object"}},
            {"name": "list_teams", "inputSchema": {"type": "object"}},
            {"name": "ListUsers", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}},
            {"name": "CreateIssue", "inputSchema": {"type": "object"}}
        ])),
        Response::Viewer,
    ])
    .await;
    let tools = result.unwrap().tools;
    let reviewed: Vec<_> = tools
        .iter()
        .filter(|tool| tool.kind == ToolKind::Read)
        .map(|tool| tool.name.as_str())
        .collect();
    assert_eq!(
        reviewed,
        ["ListIssues", "ListProjects", "ListTeams", "list_teams"]
    );
    assert_eq!(
        tools
            .iter()
            .find(|tool| tool.name == "ListIssues")
            .unwrap()
            .input,
        view_schema
    );
    assert_eq!(
        tools
            .iter()
            .find(|tool| tool.name == "ListProjects")
            .unwrap()
            .input,
        view_schema
    );
}

#[tokio::test]
async fn keeps_the_renamed_linear_tools_that_match_their_reviewed_shapes() {
    let current = calls::tests::current_tools();
    for narrow_reads in [true, false] {
        let mut listed: Vec<_> = current
            .iter()
            .map(|tool| {
                json!({"name": tool.name, "inputSchema": tool.input,
                    "annotations": {"readOnlyHint": tool.kind == ToolKind::Read}})
            })
            .collect();
        if !narrow_reads {
            listed[0]["inputSchema"] = json!({"type": "object"});
        }
        let (result, _) = fixture(&[
            Response::Initialize,
            Response::Initialized,
            Response::LinearLists(json!(listed)),
            Response::Viewer,
        ])
        .await;
        let tools: Vec<_> = result
            .unwrap()
            .tools
            .into_iter()
            .map(|tool| (tool.name, tool.kind))
            .collect();
        let expected: &[(&str, ToolKind)] = if narrow_reads {
            &[
                ("CreateIssue", ToolKind::Change),
                ("PostComment", ToolKind::Send),
                (LINEAR_RETRIEVE, ToolKind::Read),
                ("UpdateIssue", ToolKind::Change),
            ]
        } else {
            &[("CreateIssue", ToolKind::Change)]
        };
        assert_eq!(
            tools,
            expected
                .iter()
                .map(|(name, kind)| ((*name).to_owned(), *kind))
                .collect::<Vec<_>>()
        );
    }
}

#[tokio::test]
async fn a_refused_key_is_not_replayed_and_the_refusal_omits_the_echoed_key() {
    let (result, requests) = fixture(&[Response::Status("401 Unauthorized", KEY)]).await;
    assert_eq!(requests, [INITIALIZE]);
    assert_eq!(result, Err(SignInError::Refused));
    assert!(!result.unwrap_err().to_string().contains(KEY));
}

#[tokio::test]
async fn a_rate_limit_or_malformed_reply_does_not_complete_sign_in() {
    for (response, expected) in [
        (
            Response::Status("429 Too Many Requests", KEY),
            SignInError::RateLimited,
        ),
        (
            Response::Status("200 OK", "<html>unavailable</html>"),
            SignInError::UnexpectedReply,
        ),
    ] {
        let (result, requests) =
            fixture(&[Response::Initialize, Response::Initialized, response]).await;
        assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
        assert_eq!(result, Err(expected));
    }
}

#[tokio::test]
async fn an_account_response_can_refuse_a_key_after_mcp_discovery() {
    let (result, requests) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::Tools,
        Response::ViewerRefused,
    ])
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, ACCOUNT]);
    assert_eq!(result, Err(SignInError::Refused));
}

#[tokio::test]
async fn a_redirect_does_not_forward_the_key() {
    let (result, requests) = fixture(&[Response::Redirect]).await;
    assert_eq!(result, Err(SignInError::UnexpectedReply));
    assert_eq!(requests, [INITIALIZE]);
}

#[tokio::test]
async fn an_interrupted_tool_response_does_not_reconnect_its_sse_stream() {
    let (result, requests) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::InterruptedStream,
    ])
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
    assert_eq!(result, Err(SignInError::UnexpectedReply));
}

#[tokio::test]
async fn tool_discovery_continues_past_sixteen_pages() {
    let mut responses = vec![Response::Initialize, Response::Initialized];
    responses.extend((0..17).map(|index| Response::ToolPage {
        first: index,
        count: 1,
        has_more: index < 16,
    }));
    responses.push(Response::Viewer);
    let (result, requests) = fixture(&responses).await;
    assert_eq!(requests.iter().filter(|method| *method == LIST).count(), 17);
    assert_eq!(result.unwrap().tools.len(), 17);
}

#[tokio::test]
async fn a_tool_inventory_over_the_limit_fails_before_account_verification() {
    let (result, requests) = fixture(&[
        Response::Initialize,
        Response::Initialized,
        Response::ToolPage {
            first: 0,
            count: 2049,
            has_more: true,
        },
    ])
    .await;
    assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
    assert_eq!(result, Err(SignInError::UnexpectedReply));
}

#[tokio::test]
async fn a_cursor_after_the_hundredth_page_stops_discovery() {
    let mut responses = vec![Response::Initialize, Response::Initialized];
    responses.extend((0..100).map(|index| Response::ToolPage {
        first: index,
        count: 1,
        has_more: true,
    }));
    let (result, requests) = fixture(&responses).await;
    assert_eq!(requests.len(), 102);
    assert_eq!(
        requests.iter().filter(|method| *method == LIST).count(),
        100
    );
    assert_eq!(result, Err(SignInError::UnexpectedReply));
}

#[tokio::test]
async fn checks_the_live_read_hint_before_reviewing_a_known_linear_read() {
    for (read_only, other_tool, expected) in [
        (false, false, &[][..]),
        (false, true, &[("new_tool", ToolKind::Change)][..]),
        (
            true,
            true,
            &[
                ("get_issue", ToolKind::Read),
                ("new_tool", ToolKind::Change),
            ][..],
        ),
    ] {
        let mut tools = vec![json!({"name":"get_issue", "inputSchema":{"type":"object"},
            "annotations":{"readOnlyHint":read_only}})];
        if other_tool {
            tools.push(json!({"name":"new_tool", "inputSchema":{"type":"object"},
                "annotations":{"readOnlyHint":true}}));
        }
        let mut responses = vec![
            Response::Initialize,
            Response::Initialized,
            Response::LinearLists(json!(tools)),
        ];
        if !expected.is_empty() {
            responses.push(Response::Viewer);
        }
        let (result, requests) = fixture(&responses).await;
        if expected.is_empty() {
            assert_eq!(result, Err(SignInError::NoCompatibleTools));
            assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
        } else {
            let sign_in = result.unwrap();
            assert_eq!(
                sign_in
                    .tools
                    .iter()
                    .map(|tool| (tool.name.as_str(), tool.kind))
                    .collect::<Vec<_>>(),
                expected
            );
            assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, ACCOUNT]);
        }
    }
}

#[tokio::test]
async fn linear_keeps_creation_when_the_shared_save_tool_cannot_compare_an_edit() {
    for (can_read, can_create, read_argument, can_update) in [
        (false, false, "id", false),
        (false, true, "id", false),
        (true, true, "issueId", false),
        (true, true, "id", true),
    ] {
        let mut properties = json!({
            "id":{"type":"string"}, "title":{"type":"string"}, "description":{"type":"string"}
        });
        if can_create {
            properties["team"] = json!({"type":"string"});
        }
        let mut responses = vec![
            Response::Initialize,
            Response::Initialized,
            Response::LinearLists(json!([
                {"name":"get_issue","inputSchema":{"type":"object","properties":{
                    (read_argument):{"type":"string"}
                },"required":[read_argument],"additionalProperties":false},"annotations":{"readOnlyHint":can_read}},
                {"name":"save_issue","inputSchema":{"type":"object","properties":properties}}
            ])),
        ];
        if can_create || can_read {
            responses.push(Response::Viewer);
        }
        let (result, requests) = fixture(&responses).await;
        if !can_create && !can_read {
            assert_eq!(result, Err(SignInError::NoCompatibleTools));
            assert_eq!(requests, [INITIALIZE, NOTIFY, LIST]);
            continue;
        }
        let sign_in = result.unwrap();
        assert_eq!(
            sign_in.tools.iter().any(|shape| shape.name == "get_issue"),
            can_read
        );
        let supported: Vec<_> = LINEAR_CHANGES
            .iter()
            .filter(|tool| tool.checked_shape(&sign_in.tools).is_some())
            .map(|tool| tool.name)
            .collect();
        assert_eq!(
            supported,
            if can_update {
                &["create_issue", "update_issue"][..]
            } else {
                &["create_issue"][..]
            }
        );
        assert_eq!(requests, [INITIALIZE, NOTIFY, LIST, ACCOUNT]);
    }
}
