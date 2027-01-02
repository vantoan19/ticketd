//! What the Chat that builds a template may run: reading, and saving its own draft.
//! Everything else is refused before it starts, so a new command is refused until it is
//! listed here. Core closes the Workspace's tables for the same Chat (ADR 0119).

use clap::{ArgMatches, CommandFactory};

use crate::Arguments;

/// The command paths, as typed after `ticketd`.
const ALLOWED: &[&str] = &[
    "skills get",
    "skills list",
    "show",
    "list",
    "search",
    "types",
    "types show",
    "workflows",
    "workflows show",
    "instructions",
    "template list",
    "template preview",
    "template draft show",
    "template draft save",
];

const REFUSAL: &str = "This Chat builds one template draft. It can read, and save that draft with \
    `ticketd template draft save`. Everything else is refused.";

fn path(matches: &ArgMatches) -> String {
    let mut names = Vec::new();
    let mut at = matches;
    while let Some((name, next)) = at.subcommand() {
        names.push(name);
        at = next;
    }
    names.join(" ")
}

fn allows(path: &str) -> bool {
    ALLOWED.contains(&path)
}

/// Refuses a builder's Chat whatever it may not run, and answers with what clap says
/// about a command it can't read.
pub(crate) fn check(raw_args: &[std::ffi::OsString]) -> Result<(), &'static str> {
    let matches = Arguments::command().get_matches_from(raw_args);
    if allows(&path(&matches)) {
        Ok(())
    } else {
        Err(REFUSAL)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use clap::Command;

    use super::*;

    fn paths(command: &Command, above: &str, found: &mut Vec<String>) {
        for sub in command.get_subcommands() {
            let path = format!("{above} {}", sub.get_name()).trim().to_owned();
            found.push(path.clone());
            paths(sub, &path, found);
        }
    }

    /// Every command the program has, walked. One that is added is refused for a
    /// builder's Chat unless it is named here too, by somebody who decided it writes
    /// nothing but the Chat's own draft.
    #[test]
    fn a_builders_chat_may_run_only_the_commands_listed_here() {
        let may = [
            "instructions",
            "list",
            "search",
            "show",
            "skills get",
            "skills list",
            "template draft save",
            "template draft show",
            "template list",
            "template preview",
            "types",
            "types show",
            "workflows",
            "workflows show",
        ];
        let mut every = Vec::new();
        paths(&Arguments::command(), "", &mut every);
        assert!(every.len() > 100, "the walk found {} commands", every.len());
        for name in &may {
            assert!(every.iter().any(|path| path == name), "no command {name}");
        }
        let mut open: Vec<&str> = every
            .iter()
            .map(String::as_str)
            .filter(|path| allows(path))
            .collect();
        open.sort_unstable();
        assert_eq!(open, may);
    }
}
