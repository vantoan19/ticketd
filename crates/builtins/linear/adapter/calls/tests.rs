#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn linear_does_not_confirm_a_change_that_contradicts_the_approved_issue_or_text() {
    let actual = "d28a49a7-acdd-49f3-924f-2a8a49644403";
    let other = "d28a49a7-acdd-49f3-924f-2a8a49644404";
    let issue = LinearTools::default();
    let update = issue
        .prepare_change(
            UPDATE,
            Input::from_iter([
                ("id".into(), json!(actual)),
                ("title".into(), json!("Updated title")),
            ]),
        )
        .unwrap();
    let comment = issue
        .prepare_change(
            COMMENT,
            Input::from_iter([
                ("issueId".into(), json!(actual)),
                ("body".into(), json!("Updated text")),
            ]),
        )
        .unwrap();
    let result = |body| json!({"structuredContent":body,"content":[]});
    let success = result(json!({"id":actual,"identifier":"APP-21","title":"Updated title"}));
    let old_title = result(json!({"id":actual,"identifier":"APP-21","title":"Old title"}));
    let failed = result(json!({"id":actual,"identifier":"APP-21","error":"denied"}));
    let wrong_issue = result(json!({"id":actual,"issueId":other}));
    assert_eq!(update.place, actual);
    assert_eq!(comment.place, actual);
    assert!(issue.project_change(&update, &[], success).is_ok());
    assert!(issue.project_change(&update, &[], old_title).is_err());
    assert!(issue.project_change(&update, &[], failed).is_err());
    assert!(issue.project_change(&comment, &[], wrong_issue).is_err());
}

#[test]
fn linear_confirmation_rejects_the_wrong_team_and_conflicting_issue_ids() {
    let expected = "d28a49a7-acdd-49f3-924f-2a8a49644403";
    let other = "d28a49a7-acdd-49f3-924f-2a8a49644404";
    let linear = LinearTools::default();
    let create = linear
        .prepare_change(
            LINEAR_CREATE_ISSUE,
            Input::from_iter([
                ("team".into(), json!(expected)),
                ("title".into(), json!("New issue")),
            ]),
        )
        .unwrap();
    let comment = linear
        .prepare_change(
            COMMENT,
            Input::from_iter([
                ("issueId".into(), json!("APP-21")),
                ("body".into(), json!("Approved text")),
            ]),
        )
        .unwrap();
    let result = |body| json!({"structuredContent":body,"content":[]});
    let created = |team| result(json!({"id":other,"identifier":"APP-22","teamId":team}));
    assert!(
        linear
            .project_change(&create, &[], created(expected))
            .is_ok()
    );
    assert!(linear.project_change(&create, &[], created(other)).is_err());
    let create_by_alias = linear
        .prepare_change(
            LINEAR_CREATE_ISSUE,
            Input::from_iter([
                ("team".into(), json!("Engineering")),
                ("title".into(), json!("New issue")),
            ]),
        )
        .unwrap();
    let created_by_alias = |team| {
        result(json!({
            "id":other,"identifier":"APP-22","teamId":expected,
            "team":{"id":team,"name":"Engineering","key":"APP"},
        }))
    };
    assert!(
        linear
            .project_change(&create_by_alias, &[], created_by_alias(other))
            .is_err()
    );
    assert!(
        linear
            .project_change(&create_by_alias, &[], created_by_alias(expected))
            .is_ok()
    );

    let update = linear
        .prepare_change(
            UPDATE,
            Input::from_iter([("id".into(), json!(other)), ("state".into(), json!("Done"))]),
        )
        .unwrap();
    let updated = |state| {
        result(json!({
            "id":other,"identifier":"APP-22","status":"Done","state":{"name":state},
        }))
    };
    assert!(
        linear
            .project_change(&update, &[], updated("Open"))
            .is_err()
    );
    assert!(linear.project_change(&update, &[], updated("Done")).is_ok());

    let commented = |issue| {
        result(json!({
            "id":other,"issueId":expected,"issue":{"id":issue,"identifier":"APP-21"},
        }))
    };
    assert!(
        linear
            .project_change(&comment, &[], commented(expected))
            .is_ok()
    );
    assert!(
        linear
            .project_change(&comment, &[], commented(other))
            .is_err()
    );
}
