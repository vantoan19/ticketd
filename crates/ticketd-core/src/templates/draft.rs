//! What an unfinished template still misses. A draft is read by the same reader as a
//! finished file; this says in the template's own names what a finished one needs.

use std::collections::HashSet;

use serde::Serialize;

use super::{
    Template, TemplateError,
    file::{TemplateWho, TemplateWorkflow},
};
use crate::workflows::name_key;

/// One thing a draft still needs: where, and what.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TemplateMissing {
    pub at: String,
    pub what: String,
}

fn missing(at: impl Into<String>, what: impl Into<String>) -> TemplateMissing {
    TemplateMissing {
        at: at.into(),
        what: what.into(),
    }
}

fn keys<'a>(names: impl Iterator<Item = &'a str>) -> HashSet<String> {
    names.map(name_key).collect()
}

/// The number in `types[2]` for the part `types`.
fn index(part: &str, list: &str) -> Option<usize> {
    part.strip_prefix(list)?
        .strip_prefix('[')?
        .split_once(']')?
        .0
        .parse()
        .ok()
}

impl Template {
    /// Everything a person still has to add or change before the template can be kept,
    /// saved to a file or used. Empty for a finished one.
    pub fn missing(&self) -> Vec<TemplateMissing> {
        let mut found: Vec<TemplateMissing> = self
            .problems()
            .into_iter()
            .map(|problem| match problem {
                TemplateError::Invalid { path, message } => missing(self.place(&path), message),
                other => missing(self.name.clone(), other.to_string()),
            })
            .collect();
        if self.types.is_empty() && self.workflows.is_empty() {
            found.push(missing(&self.name, "add a ticket type"));
        }
        let workflows = keys(self.workflows.iter().map(|entry| entry.name.as_str()));
        let agents = keys(self.agents.iter().map(|entry| entry.name.as_str()));
        let fields = keys(self.fields.iter().map(|entry| entry.name.as_str()));
        for kind in &self.types {
            let mut need = |name: &str, known: &HashSet<String>, what: &str| {
                if !known.contains(&name_key(name)) {
                    found.push(missing(
                        &kind.name,
                        format!("{what} {name:?} is not in the template"),
                    ));
                }
            };
            if let Some(workflow) = &kind.workflow {
                need(workflow, &workflows, "the Workflow");
            }
            if let Some(agent) = &kind.agent {
                need(agent, &agents, "the Agent");
            }
            for field in &kind.fields {
                need(field, &fields, "the field");
            }
        }
        for workflow in &self.workflows {
            for step in &workflow.steps {
                if let Some(TemplateWho::Agent(who)) = &step.who
                    && !agents.contains(&name_key(&who.agent))
                {
                    found.push(missing(
                        format!("{} · {}", workflow.name, step.name),
                        format!("the Agent {:?} is not in the template", who.agent),
                    ));
                }
            }
        }
        found
    }

    /// `workflows[0].steps[2].on` as the names a person reads.
    fn place(&self, path: &str) -> String {
        let mut parts = path.split('.');
        let first = parts.next().unwrap_or_default();
        let second = parts.next().unwrap_or_default();
        let named = |name: &str| (!name.trim().is_empty()).then(|| name.to_owned());
        let workflow = |workflow: &TemplateWorkflow| {
            let step = index(second, "steps").and_then(|at| workflow.steps.get(at));
            match step {
                Some(step) => format!("{} · {}", workflow.name, step.name),
                None => workflow.name.clone(),
            }
        };
        if let Some(at) = index(first, "workflows") {
            self.workflows.get(at).map(workflow)
        } else if let Some(at) = index(first, "types") {
            self.types.get(at).and_then(|entry| named(&entry.name))
        } else if let Some(at) = index(first, "fields") {
            self.fields.get(at).and_then(|entry| named(&entry.name))
        } else if let Some(at) = index(first, "agents") {
            self.agents.get(at).and_then(|entry| named(&entry.name))
        } else if let Some(at) = index(first, "instructions") {
            self.instructions
                .get(at)
                .and_then(|entry| named(&entry.name))
        } else {
            named(&self.name)
        }
        .unwrap_or_else(|| path.to_owned())
    }
}
