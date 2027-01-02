//! An Agent's question about a Design.
//!
//! A question is an ordinary first entry of a Discussion on the Design, by the Agent, of
//! kind `question`, and everything a person reads is in its words: the question, then the
//! ready answers as a numbered list. So a ticketd that knows nothing of questions, on
//! another computer, shows both and keeps them. What it takes to answer the Agent stays on
//! this computer.

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::Serialize;

use crate::chats::journal::workspace_generation;
use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{Error, FileRevisionRef, Workspace};

/// The kind of the entry that holds a question.
pub(crate) const KIND: &str = "question";
const QUESTION_CHARS: usize = 600;
const ANSWER_CHARS: usize = 80;
const ANSWERS: usize = 3;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "artifacts.design_questions",
            requires: &["artifacts.design_messages"],
            apply: |tx| {
                Ok(tx.execute_batch(
                    "CREATE TABLE design_questions (
                     discussion_id TEXT PRIMARY KEY,
                     artifact_id TEXT NOT NULL,
                     chat_id TEXT NOT NULL,
                     -- The saved Agent that asked; none for the Chat's own Harness.
                     sent_to TEXT,
                     generation TEXT NOT NULL
                 );
                 CREATE INDEX design_questions_chat
                   ON design_questions(chat_id, artifact_id);",
                )?)
            },
            tables: &[Table::omitted(
                "design_questions",
                "which Chat on this computer asked a design question",
                Unchanged,
            )],
        },
        Migration {
            id: "artifacts.design_question_turn",
            requires: &["artifacts.design_questions"],
            apply: |tx| {
                Ok(tx.execute_batch(
                    "ALTER TABLE design_questions ADD COLUMN turn_id TEXT;
                     CREATE INDEX design_questions_turn ON design_questions(turn_id);",
                )?)
            },
            tables: &[],
        },
    ],
};

/// The words of a question's entry.
pub(crate) fn written(question: &str, answers: &[String]) -> Result<String, Error> {
    let one_line = |text: &str, limit: usize, what: &str| -> Result<String, Error> {
        let text = text.trim();
        if text.is_empty() {
            return Err(invalid(format!("{what} is empty")));
        }
        if text.contains(['\n', '\r']) {
            return Err(invalid(format!("{what} must be one line")));
        }
        if text.chars().count() > limit {
            return Err(invalid(format!(
                "{what} is longer than {limit} characters; say it shorter"
            )));
        }
        Ok(text.to_owned())
    };
    let mut body = one_line(question, QUESTION_CHARS, "the question")?;
    if answers.len() > ANSWERS {
        return Err(invalid(format!("give at most {ANSWERS} ready answers")));
    }
    let mut known: Vec<String> = Vec::new();
    for (at, answer) in answers.iter().enumerate() {
        let answer = one_line(answer, ANSWER_CHARS, "a ready answer")?;
        if known.contains(&answer) {
            return Err(invalid("each ready answer must be a different one"));
        }
        body.push_str(if at == 0 { "\n\n" } else { "\n" });
        body.push_str(&format!("{}. {answer}", at + 1));
        known.push(answer);
    }
    Ok(body)
}

/// The question and its ready answers, out of the words of its entry. Words that someone
/// gave another shape are all question.
pub(crate) fn read(body: &str) -> (String, Vec<String>) {
    let whole = || (body.to_owned(), Vec::new());
    let Some((question, list)) = body.rsplit_once("\n\n") else {
        return whole();
    };
    let answers: Option<Vec<String>> = list
        .lines()
        .enumerate()
        .map(|(at, line)| {
            line.strip_prefix(&format!("{}. ", at + 1))
                .map(str::to_owned)
        })
        .collect();
    match answers {
        Some(answers) if (1..=ANSWERS).contains(&answers.len()) => (question.to_owned(), answers),
        _ => whole(),
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One design question, as its Discussion holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignQuestion {
    pub discussion_id: String,
    pub artifact_id: String,
    /// The Design's title.
    pub title: String,
    pub question: String,
    pub answers: Vec<String>,
    /// The Agent's name.
    pub asked_by: String,
    pub asked_at: String,
    /// Not yet answered or closed.
    pub open: bool,
    /// Where it sits.
    pub pinned: Option<FileRevisionRef>,
    /// The Chat that asked, where it is on this computer and can still be answered.
    pub chat_id: Option<String>,
    /// The saved Agent that asked; none for the Chat's own Harness or an unknown Chat.
    pub agent_id: Option<String>,
}

const QUESTIONS: &str = "SELECT d.id, d.source_id, e.body, e.editing_agent, e.created_at,
        d.resolved_at IS NULL, f.pinned, c.id, q.sent_to, q.generation, a.title
    FROM discussion_entries e
    JOIN discussions d ON d.id = e.discussion_id AND d.source_kind = 'artifact'
    JOIN artifacts a ON a.id = d.source_id AND a.type = 'design'
    LEFT JOIN discussion_file_anchors f ON f.discussion_id = d.id
    LEFT JOIN design_questions q ON q.discussion_id = d.id
    LEFT JOIN chats c ON c.id = q.chat_id AND NOT c.trashed
    WHERE e.kind = 'question' AND e.parent_id IS NULL AND e.editing_agent IS NOT NULL
      AND e.id = (SELECT id FROM discussion_entries WHERE discussion_id = d.id
                  ORDER BY created_at, id LIMIT 1)";

fn questions(
    conn: &Connection,
    filter: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<DesignQuestion>, Error> {
    let generation = workspace_generation(conn)?;
    let mut statement = conn.prepare_cached(&format!(
        "{QUESTIONS} AND {filter} ORDER BY e.created_at, e.id"
    ))?;
    let mut rows = statement.query(params)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        let (question, answers) = read(&row.get::<_, String>(2)?);
        let pinned: Option<String> = row.get(6)?;
        // A Chat that came back from a backup is not the one that asked.
        let here = row.get::<_, Option<String>>(9)?.as_deref() == Some(generation.as_str());
        let chat_id: Option<String> = row.get::<_, Option<String>>(7)?.filter(|_| here);
        let agent_id = if chat_id.is_some() { row.get(8)? } else { None };
        found.push(DesignQuestion {
            discussion_id: row.get(0)?,
            artifact_id: row.get(1)?,
            question,
            answers,
            asked_by: row.get(3)?,
            asked_at: row.get(4)?,
            open: row.get(5)?,
            pinned: pinned.map(|text| serde_json::from_str(&text)).transpose()?,
            chat_id,
            agent_id,
            title: row.get(10)?,
        });
    }
    Ok(found)
}

/// The question of this Discussion, if it is one.
pub(crate) fn question(
    conn: &Connection,
    discussion_id: &str,
) -> Result<Option<DesignQuestion>, Error> {
    Ok(questions(conn, "d.id = ?1", &[&discussion_id])?.pop())
}

/// The question a Chat still waits on for this Design.
pub(crate) fn open_of_chat(
    conn: &Connection,
    chat_id: &str,
    artifact_id: &str,
) -> Result<Option<DesignQuestion>, Error> {
    Ok(questions(
        conn,
        "q.chat_id = ?1 AND d.source_id = ?2 AND d.resolved_at IS NULL",
        &[&chat_id, &artifact_id],
    )?
    .pop())
}

/// Remember which Chat turn asked.
pub(crate) fn asked(
    conn: &Connection,
    discussion_id: &str,
    artifact_id: &str,
    chat_id: &str,
    turn_id: &str,
    sent_to: Option<&str>,
) -> Result<(), Error> {
    conn.prepare_cached(
        "INSERT INTO design_questions (discussion_id, artifact_id, chat_id, sent_to, generation, turn_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        discussion_id,
        artifact_id,
        chat_id,
        sent_to,
        workspace_generation(conn)?,
        turn_id,
    ])?;
    Ok(())
}

/// Whether a Chat has worked on a Design: it sent from it, or saved a version of it.
pub(crate) fn chat_is_about(
    conn: &Connection,
    chat_id: &str,
    artifact_id: &str,
) -> Result<bool, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM design_messages
                           WHERE chat_id = ?1 AND artifact_id = ?2 AND message_id IS NOT NULL)
                 OR EXISTS(SELECT 1 FROM chat_artifact_versions c
                           JOIN artifact_versions v ON v.id = c.version_id
                           WHERE c.chat_id = ?1 AND v.artifact_id = ?2)",
        )?
        .query_row([chat_id, artifact_id], |row| row.get(0))
        .optional()?
        .unwrap_or(false))
}

impl Workspace {
    /// The questions that wait for the person, on any Design whose File is still there,
    /// oldest first. A question that arrived through sync is one of them.
    pub fn open_design_questions(&self) -> Result<Vec<DesignQuestion>, Error> {
        self.read(|workspace| {
            let mut found = questions(&workspace.connection, "d.resolved_at IS NULL", &[])?;
            found.retain(|question| !workspace.asks_about_a_removed_file(question));
            Ok(found)
        })
    }

    fn asks_about_a_removed_file(&self, question: &DesignQuestion) -> bool {
        let Some(spot) = question.pinned.as_ref().and_then(|p| p.artifact.as_ref()) else {
            return false;
        };
        self.artifact(&question.artifact_id, Some(&spot.version_id))
            .is_ok_and(|artifact| {
                artifact
                    .version
                    .members
                    .iter()
                    .any(|member| member.name == spot.member && self.file_removed(&member.file_id))
            })
    }

    /// The questions Agents asked about a Design, oldest first.
    pub fn design_questions(&self, artifact_id: &str) -> Result<Vec<DesignQuestion>, Error> {
        self.read(|workspace| questions(&workspace.connection, "d.source_id = ?1", &[&artifact_id]))
    }
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Artifact(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_and_its_answers_are_readable_words_and_read_back() {
        let answers = vec!["Keep it".to_owned(), "Clear it".to_owned()];

        let words = written("Should a declined card keep the address?", &answers).unwrap();

        assert_eq!(
            words,
            "Should a declined card keep the address?\n\n1. Keep it\n2. Clear it"
        );
        assert_eq!(
            read(&words),
            (
                "Should a declined card keep the address?".to_owned(),
                answers
            )
        );
    }

    #[test]
    fn words_without_a_list_of_answers_are_all_question() {
        for words in [
            "Keep the address?",
            "Two things:\n\nfirst this, then that",
            "Which?\n\n1. One\n2. Two\n3. Three\n4. Four",
        ] {
            assert_eq!(read(words), (words.to_owned(), Vec::new()));
        }
    }

    #[test]
    fn a_question_that_would_not_read_back_is_refused() {
        let long = "x".repeat(81);
        for (question, answers) in [
            ("", vec![]),
            ("One?\n\nTwo?", vec![]),
            ("Which?", vec![long.as_str()]),
            ("Which?", vec!["a\nb"]),
            ("Which?", vec!["a", "a"]),
            ("Which?", vec!["a", "b", "c", "d"]),
        ] {
            let answers: Vec<String> = answers.into_iter().map(str::to_owned).collect();
            assert!(
                written(question, &answers).is_err(),
                "{question:?} {answers:?}"
            );
        }
    }
}
