use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Read, Write},
};

use clap::{Args, Subcommand, ValueEnum};
use ticketd_core::{
    Template, TemplateApply, TemplateChoice, TemplateFrom, TemplatePart, TemplatePreview,
    TemplateSource, TemplateWriter, Workspace, built_in_templates,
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
    Automations,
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
            Part::Automations => Self::Automations,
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
    /// `setup.mappings` key of the preview and STEP one of its choice IDs.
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
    /// Write your setup to a file, without private links, folders, addresses and keys
    Save(SaveArgs),
    /// A template being built, which only a person can add
    Draft {
        #[command(subcommand)]
        command: DraftCommand,
    },
    /// The templates that ship with ticketd: who each is for and what it holds
    List,
    /// Review what can be added to the Workspace or Project
    Preview {
        /// A template's path, - for stdin, or a `file` of `template list`.
        file: String,
        #[command(flatten)]
        selection: Selection,
    },
    /// Add exactly what the reviewed preview shows
    Apply {
        /// The same file as in the preview.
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
    /// Which Agents wait for your yes, Workflow by Workflow. You answer in the app
    Questions,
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
pub(crate) struct SaveArgs {
    /// Where to write the file, such as bugs.ticketd.json. An existing file is kept.
    file: String,
    /// Only this ticket type, with its Workflow, fields and Agents.
    #[arg(long = "type", value_name = "TYPE", conflicts_with = "project")]
    ticket_type: Option<String>,
    /// What this Project's tickets go through. Omit both for everything you set up.
    #[arg(long)]
    project: Option<String>,
    /// The template's name. Defaults to the ticket type or "My setup".
    #[arg(long)]
    name: Option<String>,
    /// What it's for.
    #[arg(long = "for", value_name = "TEXT")]
    audience: Option<String>,
    /// Who made it, as the file says it.
    #[arg(long, default_value = "Not given")]
    author: String,
    /// Keep one of the private texts that are otherwise left out (repeatable).
    #[arg(long, value_name = "TEXT")]
    keep: Vec<String>,
}

#[derive(Subcommand)]
pub(crate) enum DraftCommand {
    /// Read a draft and its revision; in a builder's Chat, that Chat's own
    Show { id: Option<String> },
    /// Save a draft. It adds nothing to the Workspace
    Save {
        /// Path to a ticketd template JSON file, or - for stdin.
        #[arg(long)]
        file: String,
        /// The draft to save over. In a builder's Chat, its own without this.
        #[arg(long)]
        id: Option<String>,
        /// The revision you read, needed to save over a draft.
        #[arg(long)]
        revision: Option<i64>,
    },
}

#[derive(Args)]
pub(crate) struct ArgsForTemplate {
    /// Agent attribution, allowed for preview and drafts.
    #[arg(long, global = true)]
    agent: Option<String>,
    #[command(subcommand)]
    pub(crate) command: Command,
}

const BUILT_IN: &str = "built-in:";

/// A template that ships with ticketd.
struct BuiltIn {
    /// What `preview` and `apply` take.
    name: String,
    text: &'static str,
    data: serde_json::Value,
}

fn built_ins() -> Result<Vec<BuiltIn>, serde_json::Error> {
    built_in_templates()
        .iter()
        .map(|text| {
            let data: serde_json::Value = serde_json::from_str(text)?;
            let title = data["name"].as_str().unwrap_or_default();
            let name = format!("{BUILT_IN}{}", title.to_lowercase().replace(' ', "-"));
            Ok(BuiltIn { name, text, data })
        })
        .collect()
}

fn list(output: &mut impl Write) -> Result<(), Box<dyn std::error::Error>> {
    let listed: Vec<_> = built_ins()?
        .into_iter()
        .map(|BuiltIn { name, data, .. }| {
            let each = |part: &str, keys: &[&str]| -> Vec<serde_json::Value> {
                data[part]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|entry| {
                        keys.iter()
                            .map(|key| ((*key).to_owned(), entry[*key].clone()))
                            .collect::<serde_json::Map<_, _>>()
                            .into()
                    })
                    .collect()
            };
            serde_json::json!({
                "file": name,
                "name": data["name"],
                "for": data["for"],
                "category": data["category"],
                "types": each("types", &["name", "about", "workflow"]),
                "agents": each("agents", &["name", "role", "runs_with"]),
            })
        })
        .collect();
    output::write_json(output, &listed)
}

fn read_template(file: &str) -> Result<Template, Box<dyn std::error::Error>> {
    if file.starts_with(BUILT_IN) {
        let built_in = built_ins()?
            .into_iter()
            .find(|built_in| built_in.name == file)
            .ok_or_else(|| {
                format!("No template is called {file:?}. See `ticketd template list`.")
            })?;
        return Ok(Template::read(built_in.text.as_bytes())?);
    }
    Ok(if file == "-" {
        Template::read_from(std::io::stdin().lock())?
    } else {
        Template::read_from(File::open(file)?)?
    })
}

/// A draft may still be unfinished; the answer says what it misses.
fn read_draft(file: &str) -> Result<Template, Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    let limit = ticketd_core::MAX_TEMPLATE_BYTES + 1;
    if file == "-" {
        std::io::stdin()
            .lock()
            .take(limit)
            .read_to_end(&mut bytes)?;
    } else {
        File::open(file)?.take(limit).read_to_end(&mut bytes)?;
    }
    Ok(Template::read_draft(&bytes)?)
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

/// Names only what isn't ready here. This command can ask ticketd's own sign-ins, not
/// which Chat apps are installed.
fn keep_missing(workspace: &Workspace, preview: &mut TemplatePreview) {
    preview.keep_missing(&|_| true, &|name| workspace.service_connected(name));
}

fn save(args: SaveArgs, output: &mut impl Write) -> Result<(), Box<dyn std::error::Error>> {
    let name = args
        .name
        .or_else(|| args.ticket_type.clone())
        .unwrap_or_else(|| "My setup".into());
    let source = match (args.ticket_type, args.project) {
        (Some(kind), _) => TemplateSource::Type(kind),
        (None, Some(project)) => TemplateSource::Project(project),
        (None, None) => TemplateSource::Everything,
    };
    let template = open_current()?.template_from(&TemplateFrom {
        source,
        name,
        audience: args.audience,
        author: args.author,
    })?;
    let keep: BTreeSet<String> = args.keep.into_iter().collect();
    let mut left_out = template.private_texts()?;
    for text in &keep {
        if !left_out.iter().any(|found| &found.text == text) {
            return Err(format!("The template has no private text {text:?} to keep.").into());
        }
    }
    left_out.retain(|found| !keep.contains(&found.text));
    let template = template.without_private(&keep)?;
    let text = template.write()?;
    File::create_new(&args.file)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|error| format!("Could not write {}: {error}", args.file))?;
    output::write_json(
        output,
        &serde_json::json!({
            "file": args.file,
            "name": template.name(),
            "left_out": left_out,
            "notice": "ticketd can miss something private in your texts. Read the file before you share it.",
        }),
    )
}

fn draft(
    command: DraftCommand,
    origin: &Origin,
    output: &mut impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let chat = origin.chat_id.as_deref();
    match command {
        DraftCommand::Show { id } => {
            let workspace = open_current()?;
            let draft = match id {
                Some(id) => workspace.saved_template(&id)?,
                None => chat
                    .map(|chat| workspace.chat_template_draft(chat))
                    .transpose()?
                    .flatten()
                    .ok_or("Give the ID of a draft: this Chat has none of its own.")?,
            };
            output::write_json(output, &draft)
        }
        DraftCommand::Save { file, id, revision } => {
            let template = read_draft(&file)?;
            let mut workspace = open_current()?;
            workspace.act_from_command_line()?;
            if let Some(chat) = chat {
                workspace.act_for_chat_call(chat, origin.call_id.as_deref())?;
            }
            let id = match (id, chat) {
                (Some(id), _) => Some(id),
                (None, Some(chat)) => workspace.chat_template_draft(chat)?.map(|draft| draft.id),
                (None, None) => None,
            };
            let over = match &id {
                Some(id) => Some((
                    id.as_str(),
                    revision.ok_or(
                        "Give --revision: read the draft with `ticketd template draft show`.",
                    )?,
                )),
                None => None,
            };
            let saved = retry::on_workspace_lock(None, "save template draft", || {
                workspace.save_template_draft(over, chat, &template)
            })?;
            output::write_json(output, &saved)
        }
    }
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
        Command::Save(args) => {
            if writer.require_person().is_err() {
                return Err(
                    "A person saves a template to a file. Save it as a draft instead.".into(),
                );
            }
            save(args, output)
        }
        Command::Draft { command } => draft(command, origin, output),
        Command::List => list(output),
        Command::Preview { file, selection } => {
            let template = read_template(&file)?;
            let workspace = open_current()?;
            let mut preview = workspace.preview_template(&template, &selection.choice()?)?;
            keep_missing(&workspace, &mut preview);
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
            let mut result = retry::on_workspace_lock(Some(&id), "apply template", || {
                workspace.use_template_as(&id, &template, &choice, &basis, writer)
            })?;
            match &mut result {
                TemplateApply::Applied(used) => keep_missing(&workspace, &mut used.preview),
                TemplateApply::Review(preview) => keep_missing(&workspace, preview),
            }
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
        Command::Questions => output::write_json(output, &open_current()?.agents_questions()?),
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
