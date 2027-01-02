//! What each kind of Chat offers and says.

use ticketd_core::today::{TodayAction, TodayBucket, TodayTarget};
use ticketd_core::{WriteRequest, WriteResult};

use super::*;

impl Fixture {
    fn sql(&self, sql: &str) {
        rusqlite::Connection::open(self._dir.path().join("workspace.sqlite3"))
            .unwrap()
            .execute_batch(&format!(
                "PRAGMA foreign_keys = OFF; {}",
                sql.replace("{chat}", &self.chat)
            ))
            .unwrap();
    }

    /// What every choice says against itself.
    fn refusals(&self) -> Vec<Option<String>> {
        self.choices()
            .agents
            .into_iter()
            .map(|choice| choice.blocker.map(|blocker| blocker.sentence))
            .collect()
    }
}

#[test]
fn a_run_s_chat_says_to_reply_first_and_one_taken_over_is_offered() {
    let f = fixture();
    f.sql("UPDATE chats SET automation_run_id = 'run' WHERE id = '{chat}'");
    let reply_first = "This Chat belongs to an Automation. Reply in it to take it over, then \
                       hand it off.";
    assert_eq!(
        f.refusals(),
        [Some(reply_first.to_owned()), Some(reply_first.to_owned())]
    );
    let refused = begin_request(&f.workspace, f.input("first", None), &[]).unwrap_err();
    assert_eq!(refused.message, reply_first);

    f.sql("UPDATE chats SET automation_run_id = NULL WHERE id = '{chat}'");
    assert_eq!(f.refusals(), [None, None]);
}

#[test]
fn a_chat_given_a_todo_is_offered_and_says_where_the_answer_goes() {
    let mut f = fixture();
    let WriteResult::Today(added) = f
        .workspace
        .write(
            None,
            WriteRequest::Today {
                action: TodayAction::Add {
                    target: TodayTarget::Text {
                        words: "Check the receipts".into(),
                    },
                    note: None,
                    day: Some(TodayBucket::Later),
                    tomorrow: false,
                },
            },
        )
        .unwrap()
    else {
        panic!("a to-do");
    };
    let (row, request) = (added.todo.id, Uuid::new_v4());
    f.workspace
        .save_today_chat_start(request, &row, "{}", &added.todo.revision)
        .unwrap();
    f.workspace.bind_today_chat_start(request, &f.chat).unwrap();
    f.workspace
        .record_today_delegation(request, &row, None, "Claude Code")
        .unwrap();

    let offered = f.choices();
    let said: Vec<_> = offered
        .agents
        .iter()
        .map(|choice| (choice.blocker.is_some(), choice.notes.clone()))
        .collect();
    assert_eq!(
        said,
        [
            (
                false,
                vec!["This to-do stays on Today, and Elsewhere answers it.".to_owned()]
            ),
            (
                false,
                vec!["This to-do stays on Today, and Reviewer answers it.".to_owned()]
            ),
        ]
    );
}

#[test]
fn a_planning_chat_is_offered_and_says_the_saved_helper_stays() {
    let f = fixture();
    f.sql(
        "INSERT INTO today_planning_chats (chat_id, day, helper)
         VALUES ('{chat}', '2999-01-01', '{\"kind\":\"app\",\"id\":\"claude-code\"}')",
    );
    let offered = f.choices();
    let said: Vec<_> = offered
        .agents
        .iter()
        .map(|choice| (choice.blocker.is_some(), choice.notes.clone()))
        .collect();
    let note = |name: &str| {
        vec![format!(
            "{name} carries on with this day's planning. Your saved planning helper stays as \
             it is."
        )]
    };
    assert_eq!(
        said,
        [(false, note("Elsewhere")), (false, note("Reviewer"))]
    );

    f.sql("UPDATE today_planning_chats SET day = '2000-01-01' WHERE chat_id = '{chat}'");
    let passed = "This planning Chat is for a day that has passed.";
    assert_eq!(
        f.refusals(),
        [Some(passed.to_owned()), Some(passed.to_owned())]
    );
}

#[test]
fn a_home_chat_says_it_stays_its_agents() {
    let f = fixture();
    let home = &f.reviewer;
    f.sql(&format!(
        "INSERT INTO agent_home_chats (chat_id, agent_id) VALUES ('{{chat}}', '{home}')"
    ));
    // The Home's own Agent is where the Chat is, so only others are offered.
    let said: Vec<_> = f
        .choices()
        .agents
        .into_iter()
        .map(|choice| (choice.blocker.is_some(), choice.notes))
        .collect();
    let stays = "This stays Reviewer's Home Chat. Elsewhere gets none of Reviewer's Home \
                 defaults or memory.";
    assert_eq!(said, [(false, vec![stays.to_owned()])]);
}
