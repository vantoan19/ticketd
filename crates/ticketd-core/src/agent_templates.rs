//! The built-in starting points for a new Agent. A template is only a proposed profile:
//! nothing is saved until the person reviews it and creates the Agent.

use serde::Serialize;

use crate::AgentChanges;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentTemplate {
    pub id: &'static str,
    /// What an Agent created from this starts as.
    pub profile: AgentChanges,
}

/// Name, avatar, description and instructions.
const TEMPLATES: [(&str, [&str; 4]); 4] = [
    (
        "reviewer",
        [
            "Reviewer",
            "owl",
            "Finds gaps and risks before they ship",
            "Challenge ambiguity. Lead with the most consequential counterexample, \
             and say what evidence would settle it. Be direct and kind.",
        ],
    ),
    (
        "researcher",
        [
            "Researcher",
            "whale",
            "Finds what is already known and where it says so",
            "Search earlier Tickets, Documents and Plans before answering. Link what you \
             used, and separate what a source says from what you infer.",
        ],
    ),
    (
        "planner",
        [
            "Planner",
            "ghost",
            "Turns a goal into small, checkable steps",
            "Ask what done looks like. Break the work into steps a person can verify, \
             name what blocks what, and flag the decisions that are expensive to reverse.",
        ],
    ),
    (
        "writer",
        [
            "Writer",
            "fox",
            "Makes documents quick to read",
            "Put the outcome first. Use plain words and short sentences, cut repetition, \
             and keep the author's meaning.",
        ],
    ),
];

pub fn agent_templates() -> Vec<AgentTemplate> {
    TEMPLATES
        .iter()
        .map(
            |(id, [name, avatar, description, instructions])| AgentTemplate {
                id,
                profile: AgentChanges {
                    name: Some((*name).into()),
                    avatar: Some((*avatar).into()),
                    description: Some((*description).into()),
                    instructions: Some((*instructions).into()),
                    ..AgentChanges::default()
                },
            },
        )
        .collect()
}
