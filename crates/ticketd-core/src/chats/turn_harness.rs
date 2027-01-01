//! Which Harness did each part of a Chat's history.
//!
//! A Chat can change who does its work, so the history never reads the Chat's current
//! Harness: each Turn keeps its own.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use super::ChatTurn;
use crate::{Error, Workspace};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TurnHarness {
    turn_id: String,
    position: i64,
    harness: String,
}

/// The Harness of every Turn of one Chat, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnHarnesses(Vec<TurnHarness>);

impl TurnHarnesses {
    /// Adds the Turns of `other` that this list does not have.
    pub fn merge(&mut self, other: &Self) {
        let known: HashSet<String> = self.0.iter().map(|turn| turn.turn_id.clone()).collect();
        for turn in &other.0 {
            if !known.contains(&turn.turn_id) {
                self.insert(turn.clone());
            }
        }
    }

    fn insert(&mut self, turn: TurnHarness) {
        let at = self
            .0
            .partition_point(|known| known.position <= turn.position);
        self.0.insert(at, turn);
    }

    /// Keeps a Turn seen since the list was read.
    pub fn note(&mut self, turn: &ChatTurn) {
        if turn.harness.is_empty() {
            return;
        }
        if let Some(known) = self.0.iter_mut().find(|known| known.turn_id == turn.id) {
            known.harness.clone_from(&turn.harness);
            return;
        }
        self.insert(TurnHarness {
            turn_id: turn.id.clone(),
            position: turn.position,
            harness: turn.harness.clone(),
        });
    }

    /// The Harness that did what stands at `position` of the history: its Turn's, else
    /// that of the last Turn that began before it, else `chat_harness`, the Chat's own.
    pub fn of<'a>(
        &'a self,
        turn_id: Option<&str>,
        position: i64,
        chat_harness: &'a str,
    ) -> &'a str {
        turn_id
            .and_then(|id| self.0.iter().rev().find(|turn| turn.turn_id == id))
            .or_else(|| {
                let before = self.0.partition_point(|turn| turn.position <= position);
                before.checked_sub(1).and_then(|at| self.0.get(at))
            })
            .map_or(chat_harness, |turn| turn.harness.as_str())
    }
}

pub(super) fn read(connection: &Connection, chat_id: &str) -> Result<TurnHarnesses, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT id, position, harness FROM chat_turns WHERE chat_id = ?1 ORDER BY position",
    )?;
    let turns = statement
        .query_map([chat_id], |row| {
            Ok(TurnHarness {
                turn_id: row.get(0)?,
                position: row.get(1)?,
                harness: row.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(TurnHarnesses(turns))
}

impl Workspace {
    /// The Harness of each of the Chat's Turns, whatever part of the history is read.
    pub fn chat_turn_harnesses(&self, chat_id: &str) -> Result<TurnHarnesses, Error> {
        crate::read_scope::run(&self.connection, |connection| read(connection, chat_id))
    }
}
