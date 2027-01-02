use std::{collections::BTreeMap, fs::File, io::Write};

use clap::{Args, Subcommand, ValueEnum};
use ticketd_core::{
    Template, TemplateApply, TemplateChoice, TemplatePart, TemplateWriter, Workspace,
};
use uuid::Uuid;

use crate::{Origin, output, retry};

#[derive(Clone, Copy, ValueEnum)]
enum Part {
    Types,
    Workflows,
    Fields,
    Tags,
    Instructions,
    Agents,
    Examples,
}

impl From<Part> for TemplatePart {
    fn from(part: Part) -> Self {
        match part {
            Part::Types => Self::Types,
            Part::Workflows => Self::Workflows,
            Part::Fields => Self::Fields,
            Part::Tags => Self::Tags,
            Part::Instructions => Self::Instructions,
            Part::Agents => Self::Agents,
            Part::Examples => Self::Examples,
        }
    }
}

#[derive(Args)]
pub(crate) struct Selection {
    /// Apply to this Project ID. Omit for the Workspace.
    #[arg(long)]
    project: Option<String>,
    /// Leave out a part (repeatable).
    #[arg(long, value_enum)]
    without: Vec<Part>,
    /// Let this existing ticket type follow the included Workflow (repeatable).
    #[arg(long, value_name = "TYPE")]
    take: Vec<String>,
    /// Give a field a different name (repeatable).
    #[arg(long, value_name = "OLD=NEW", value_parser = field_rename)]
    rename_field: Vec<(String, String)>,
    /// Send tickets of a taken type to another step (repeatable). KEY is a
    /// `setup.mappings` key of the preview and STEP the ID of one of its choices.
    #[arg(long = "move", value_name = "KEY=STEP", value_parser = ticket_move)]
    moves: Vec<(String, String)>,
}

fn ticket_move(text: &str) -> Result<(String, String), String> {
    // A key can itself hold "=", a step ID never does.
    text.rsplit_once('=')
        .filter(|(key, step)| !key.is_empty() && !step.is_empty())
        .map(|(key, step)| (key.to_owned(), step.to_owned()))
        .ok_or_else(|| "give the move as KEY=STEP".into())
}

fn field_rename(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .filter(|(old, new)| !old.trim().is_empty() && !new.trim().is_empty())
        .map(|(old, new)| (old.trim().to_owned(), new.trim().to_owned()))
        .ok_or_else(|| "give the original and new name as OLD=NEW".into())
}

impl Selection {
    fn choice(self) -> Result<TemplateChoice, Box<dyn std::error::Error>> {
        let mut rename_fields = BTreeMap::new();
        for (old, new) in self.rename_field {
            if rename_fields.insert(old.to_lowercase(), new).is_some() {
                return Err(format!("Choose one name for the {old:?} field.").into());
            }
        }
        Ok(TemplateChoice {
            project: self.project,
            without: self.without.into_iter().map(Into::into).collect(),
            take: self.take.into_iter().collect(),
            rename_fields,
            moves: self.moves.into_iter().collect(),
        })
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Review what can be added to the Workspace or Project
    Preview {
        /// Path to a ticketd template JSON file, or - for stdin.
        file: String,
        #[command(flatten)]
        selection: Selection,
    },
    /// Add exactly what the reviewed preview shows
    Apply {
        /// Path to the same ticketd template JSON file, or - for stdin.
        file: String,
        #[command(flatten)]
        selection: Selection,
        /// Basis printed by preview, using the same options.
        #[arg(long)]
        basis: String,
        /// Repeating the same request returns the saved result.
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Take back an applied template whose parts are still unused
    Undo {
        /// ID returned by apply.
        id: String,
        /// Repeating the same request returns the saved result.
        #[arg(long)]
        request_id: Option<String>,
    },
}

#[derive(Args)]
pub(crate) struct ArgsForTemplate {
    /// Agent attribution, allowed for preview.
    #[arg(long, global = true)]
    agent: Option<String>,
    #[command(subcommand)]
    pub(crate) command: Command,
}

fn read_template(file: &str) -> Result<Template, Box<dyn std::error::Error>> {
    Ok(if file == "-" {
        Template::read_from(std::io::stdin().lock())?
    } else {
        Template::read_from(File::open(file)?)?
    })
}

fn open_current() -> Result<Workspace, Box<dyn std::error::Error>> {
    let workspace = match ticketd_core::test_workspace_env() {
        Some(path) => ticketd_core::workspace_file(path)?,
        None => ticketd_core::default_workspace_file()?,
    };
    if workspace.format_version != Some(ticketd_core::FORMAT_VERSION) {
        return Err(
            "Open this Workspace in the current ticketd app before using templates.".into(),
        );
    }
    Ok(Workspace::open_existing(&workspace.path)?)
}

pub(crate) fn run(
    args: ArgsForTemplate,
    origin: &Origin,
    output: &mut impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let writer = TemplateWriter {
        agent: args.agent.as_deref(),
        chat: origin.chat_id.as_deref(),
        run: origin.automation_run_id.as_deref(),
    };
    match args.command {
        Command::Preview { file, selection } => {
            let template = read_template(&file)?;
            let workspace = open_current()?;
            let preview = workspace.preview_template(&template, &selection.choice()?)?;
            output::write_json(output, &preview)
        }
        Command::Apply {
            file,
            selection,
            basis,
            request_id,
        } => {
            writer.require_person()?;
            let template = read_template(&file)?;
            let choice = selection.choice()?;
            let mut workspace = open_current()?;
            workspace.act_from_command_line()?;
            let id = request_id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let result = retry::on_workspace_lock(Some(&id), "apply template", || {
                workspace.use_template_as(&id, &template, &choice, &basis, writer)
            })?;
            output::write_json(output, &result)?;
            if let TemplateApply::Review(preview) = result {
                if preview.conflicts.is_empty() {
                    return Err(
                        "The preview changed. Review the returned preview and use its basis."
                            .into(),
                    );
                }
                return Err(
                    "Resolve the conflicts in the template preview before applying.".into(),
                );
            }
            Ok(())
        }
        Command::Undo { id, request_id } => {
            writer.require_person()?;
            let mut workspace = open_current()?;
            workspace.act_from_command_line()?;
            let request_id = request_id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let undone = retry::on_workspace_lock(Some(&request_id), "undo template", || {
                workspace.undo_template_as(&request_id, &id, writer)
            })?;
            output::write_json(output, &undone)
        }
    }
}
