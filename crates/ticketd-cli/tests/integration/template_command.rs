use std::{
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};
use ticketd_core::{AUTOMATION_RUN_ID_VARIABLE, CHAT_ID_VARIABLE, Workspace};

fn cli(path: &Path) -> Command {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_ticketd"));
    cli.env("TICKETD_TEST_WORKSPACE", path);
    cli.env_remove(CHAT_ID_VARIABLE);
    cli.env_remove(AUTOMATION_RUN_ID_VARIABLE);
    cli
}

#[allow(clippy::unwrap_used)]
fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn template_person_adds_exact_preview_and_agents_can_only_preview() {
    let directory = tempfile::tempdir().unwrap();
    let workspace_path = directory.path().join("workspace.sqlite3");
    let workspace = Workspace::open(&workspace_path).unwrap();
    let template = directory.path().join("starter.ticketd.json");
    std::fs::write(
        &template,
        serde_json::to_vec(&json!({
            "ticketd": "template",
            "format": 1,
            "name": "Starter",
            "version": 1,
            "author": "A person",
            "types": [{ "name": "Bug", "workflow": "Missing" }],
            "tags": [{ "name": "starter", "one_of": "Group" }]
        }))
        .unwrap(),
    )
    .unwrap();
    let file = template.to_str().unwrap();
    let before = workspace.change_token().unwrap();

    let preview = success(
        cli(&workspace_path)
            .env(CHAT_ID_VARIABLE, "synthetic-chat")
            .env(AUTOMATION_RUN_ID_VARIABLE, "synthetic-run")
            .args(["template", "preview", file, "--agent", "Agent"])
            .output()
            .unwrap(),
    );
    assert_eq!(preview["name"], "Starter");
    let basis = preview["basis"].as_str().unwrap();
    for origin in [
        None,
        Some(CHAT_ID_VARIABLE),
        Some(AUTOMATION_RUN_ID_VARIABLE),
    ] {
        let mut command = cli(&workspace_path);
        command.args(["template", "apply", file, "--basis", basis]);
        if let Some(variable) = origin {
            command.env(variable, "synthetic");
        } else {
            command.args(["--agent", "Agent"]);
        }
        let result = command.output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("A person adds or undoes"));
    }
    assert_eq!(workspace.change_token().unwrap(), before);

    let args = [
        "template",
        "apply",
        file,
        "--basis",
        basis,
        "--request-id",
        "apply",
    ];
    let applied = success(cli(&workspace_path).args(args).output().unwrap());
    assert_eq!(applied["kind"], "applied");
    assert_eq!(applied["preview"], preview);
    assert_eq!(
        success(cli(&workspace_path).args(args).output().unwrap()),
        applied
    );

    let stale = cli(&workspace_path)
        .args(["template", "apply", file, "--basis", basis])
        .output()
        .unwrap();
    assert_eq!(stale.status.code(), Some(1));
    let review: Value = serde_json::from_slice(&stale.stdout).unwrap();
    assert_eq!(review["kind"], "review");
    assert_eq!(review["added"], json!([]));
    assert_eq!(review["existing"].as_array().unwrap().len(), 2);

    let same = success(
        cli(&workspace_path)
            .args([
                "template",
                "apply",
                file,
                "--basis",
                review["basis"].as_str().unwrap(),
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(same["message"], "All available parts are already there.");
    assert!(same["id"].is_null());

    let id = applied["id"].as_str().unwrap();
    let denied = cli(&workspace_path)
        .env(CHAT_ID_VARIABLE, "synthetic-chat")
        .args(["template", "undo", id])
        .output()
        .unwrap();
    assert_eq!(denied.status.code(), Some(1));
    assert!(workspace.ticket_type("Bug").is_ok());
    let undone = success(
        cli(&workspace_path)
            .args(["template", "undo", id])
            .output()
            .unwrap(),
    );
    assert_eq!(undone["undone"], id);
    assert_eq!(undone["notices"], preview["notices"]);
    assert!(workspace.ticket_type("Bug").is_err());
}

#[test]
fn template_preview_refuses_bad_input_before_creating_a_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let file = directory.path().join("bad.json");
    std::fs::write(&file, "{").unwrap();
    let result = cli(&workspace)
        .args(["template", "preview", file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("damaged"));
    assert!(!workspace.exists());
}

#[test]
#[allow(clippy::unwrap_used)]
fn the_command_previews_what_core_gives_the_app_and_sends_taken_tickets_where_it_is_told() {
    use ticketd_core::{Template, TemplateChoice, TicketPatch};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let file = directory.path().join("fixes.ticketd.json");
    let text = json!({
        "ticketd": "template", "format": 1, "name": "Fixes", "version": 1, "author": "A",
        "types": [{ "name": "Bug", "workflow": "Bug Fixing" }],
        "workflows": [{ "name": "Bug Fixing", "steps": [
            { "name": "Needs triage", "kind": "Todo", "start": true },
            { "name": "Fixing", "kind": "In progress" },
            { "name": "Done", "kind": "Done" }
        ]}]
    })
    .to_string();
    std::fs::write(&file, &text).unwrap();
    let file = file.to_str().unwrap();
    // A Bug of yours with a ticket, on Everyday.
    let own = Template::read(
        br#"{"ticketd":"template","format":1,"name":"Own","version":1,"author":"A",
            "types":[{"name":"Bug"}]}"#,
    )
    .unwrap();
    let choice = TemplateChoice::default();
    let basis = workspace.preview_template(&own, &choice).unwrap().basis;
    workspace
        .use_template("own", &own, &choice, &basis)
        .unwrap();
    let ticket = workspace
        .create_ticket_with_patch(
            "Export splits titles",
            None,
            None,
            TicketPatch {
                ticket_type: Some(Some("Bug".into())),
                ..Default::default()
            },
        )
        .unwrap()
        .reference;

    let mut choice = TemplateChoice::default();
    choice.take.insert("Bug".into());
    let app = serde_json::to_value(
        workspace
            .preview_template(&Template::read(text.as_bytes()).unwrap(), &choice)
            .unwrap(),
    )
    .unwrap();
    let command = success(
        cli(&path)
            .args(["template", "preview", file, "--take", "Bug"])
            .output()
            .unwrap(),
    );
    for part in ["added", "existing", "unavailable", "conflicts"] {
        assert_eq!(command[part], app[part], "{part}");
    }
    // Each preview picks the new Workflow's ids; everything else is the same.
    let without_ids = |preview: &Value| {
        let mut mappings = preview["setup"]["mappings"].clone();
        for mapping in mappings.as_array_mut().into_iter().flatten() {
            if let Some(mapping) = mapping.as_object_mut() {
                for entry in ["key", "workflow_id", "suggested", "choices"] {
                    mapping.remove(entry);
                }
            }
        }
        mappings
    };
    assert_eq!(without_ids(&command), without_ids(&app));
    let offered = |preview: &Value| {
        preview["setup"]["mappings"][0]["choices"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|choice| choice["name"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(offered(&command), offered(&app));

    let mapping = &command["setup"]["mappings"][0];
    let fixing = mapping["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|choice| choice["name"] == "Fixing")
        .unwrap();
    let moved = format!(
        "{}={}",
        mapping["key"].as_str().unwrap(),
        fixing["id"].as_str().unwrap()
    );
    let preview = success(
        cli(&path)
            .args([
                "template", "preview", file, "--take", "Bug", "--move", &moved,
            ])
            .output()
            .unwrap(),
    );
    success(
        cli(&path)
            .args([
                "template",
                "apply",
                file,
                "--take",
                "Bug",
                "--move",
                &moved,
                "--basis",
                preview["basis"].as_str().unwrap(),
            ])
            .output()
            .unwrap(),
    );
    let place = workspace.show_ticket(&ticket).unwrap().place.unwrap();
    assert_eq!(place.step.name, "Fixing");
}

#[test]
fn a_person_saves_a_file_and_an_agent_only_saves_a_draft() {
    let directory = tempfile::tempdir().unwrap();
    let workspace_path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&workspace_path).unwrap();
    guide(&mut workspace, "Ask mia@mori.invalid first.");
    let file = directory.path().join("mine.ticketd.json");
    let path = file.to_str().unwrap();

    let refused = cli(&workspace_path)
        .env(CHAT_ID_VARIABLE, "synthetic-chat")
        .args(["template", "save", path])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("Save it as a draft"));
    assert!(!file.exists());

    let saved = success(
        cli(&workspace_path)
            .args(["template", "save", path])
            .output()
            .unwrap(),
    );
    assert_eq!(saved["left_out"][0]["text"], "mia@mori.invalid");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("mia@"));
    // An existing file is kept as it is.
    let again = cli(&workspace_path)
        .args(["template", "save", path, "--keep", "mia@mori.invalid"])
        .output()
        .unwrap();
    assert_eq!(again.status.code(), Some(1));
    assert!(!std::fs::read_to_string(&file).unwrap().contains("mia@"));

    let in_chat = |args: &[&str]| {
        cli(&workspace_path)
            .env(CHAT_ID_VARIABLE, "synthetic-chat")
            .args(args)
            .output()
            .unwrap()
    };
    let export = workspace.export().unwrap();
    let draft = success(in_chat(&["template", "draft", "save", "--file", path]));
    assert_eq!(draft["draft"], true);
    assert_eq!(draft["revision"], 1);
    assert_eq!(
        success(in_chat(&["template", "draft", "show"]))["id"],
        draft["id"]
    );
    let blind = in_chat(&["template", "draft", "save", "--file", path]);
    assert!(String::from_utf8_lossy(&blind.stderr).contains("--revision"));
    let next = success(in_chat(&[
        "template",
        "draft",
        "save",
        "--file",
        path,
        "--revision",
        "1",
    ]));
    assert_eq!(next["id"], draft["id"]);
    assert_eq!(next["revision"], 2);
    assert_eq!(workspace.export().unwrap(), export);
}

/// Makes the Workspace's Agent guide with these words and uses it.
#[allow(clippy::unwrap_used)]
fn guide(workspace: &mut Workspace, body: &str) -> ticketd_core::Document {
    use ticketd_core::{DocumentPatch, WriteRequest, WriteResult};

    let WriteResult::Document(guide) = workspace
        .write(None, WriteRequest::CreateWorkflowGuide)
        .unwrap()
    else {
        unreachable!("creating a guide returns a Document")
    };
    workspace
        .change_document(
            &guide.id,
            DocumentPatch {
                title: Some(Some("How we work".to_owned())),
                body: Some(body.to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .write(
            None,
            WriteRequest::ChooseWorkflowGuide {
                id: Some(guide.id.clone()),
            },
        )
        .unwrap();
    workspace.show_document(&guide.id).unwrap()
}

#[test]
fn only_a_person_lets_a_templates_agents_start() {
    let directory = tempfile::tempdir().unwrap();
    let workspace_path = directory.path().join("workspace.sqlite3");
    let workspace = Workspace::open(&workspace_path).unwrap();
    let template = directory.path().join("agents.ticketd.json");
    std::fs::write(
        &template,
        serde_json::to_vec(&json!({
            "ticketd": "template",
            "format": 1,
            "name": "Fixes",
            "version": 1,
            "author": "A person",
            "workflows": [{ "name": "Fixing", "steps": [
                { "name": "Fix", "kind": "In progress", "start": true, "on": { "Fixed": "Done" },
                  "who": { "agent": "Folio", "starts": "automatic", "access": "edit" } },
                { "name": "Done", "kind": "Done" }
            ] }],
            "agents": [{ "name": "Folio", "role": "Engineer", "runs_with": "codex",
                         "instructions": "Keep Linear up to date." }]
        }))
        .unwrap(),
    )
    .unwrap();
    let file = template.to_str().unwrap();
    let preview = success(
        cli(&workspace_path)
            .args(["template", "preview", file])
            .output()
            .unwrap(),
    );
    assert_eq!(
        preview["needs"],
        json!([{ "kind": "service", "name": "Linear", "agents": ["Folio"], "checked": true }])
    );
    let applied = success(
        cli(&workspace_path)
            .args([
                "template",
                "apply",
                file,
                "--basis",
                preview["basis"].as_str().unwrap(),
            ])
            .output()
            .unwrap(),
    );
    let flow = applied["workflows"][0].as_str().unwrap();
    let asked = success(
        cli(&workspace_path)
            .args(["template", "questions"])
            .output()
            .unwrap(),
    );
    assert_eq!(asked[0]["agents"][0]["name"], "Folio");
    assert_eq!(asked[0]["agents"][0]["access"], "edit");

    let before = workspace.change_token().unwrap();
    for origin in [
        None,
        Some(CHAT_ID_VARIABLE),
        Some(AUTOMATION_RUN_ID_VARIABLE),
    ] {
        let mut command = cli(&workspace_path);
        command.args(["template", "allow", flow]);
        if let Some(variable) = origin {
            command.env(variable, "synthetic");
        } else {
            command.args(["--agent", "Agent"]);
        }
        let result = command.output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("A person"));
    }
    assert_eq!(workspace.change_token().unwrap(), before);

    let allowed = success(
        cli(&workspace_path)
            .args(["template", "allow", flow])
            .output()
            .unwrap(),
    );
    assert!(workspace.step_automations().unwrap()[0].on);
    success(
        cli(&workspace_path)
            .args(["template", "disallow", allowed["id"].as_str().unwrap()])
            .output()
            .unwrap(),
    );
    assert!(!workspace.step_automations().unwrap()[0].on);
}
