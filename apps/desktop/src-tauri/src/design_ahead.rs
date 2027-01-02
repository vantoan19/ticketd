//! Draws a Design's screens as soon as its new version is there, saved here or come
//! by sync, so that the first look finds pictures (ADR 0080). It is told by what
//! already hears that the Workspace changed, and asks one thing of it.

use tauri::{AppHandle, Manager, Theme};
use ticketd_core::{ArtifactDesignStatus, Error, Workspace};

use crate::{
    StartupGate,
    command_dispatch::blocking,
    design_pictures::{Job, draw_ahead, job},
    open_workspace, wake,
};

/// The smallest width the canvas asks for, which it shows a whole Design with.
const WIDTH: u32 = 200;

/// A Design's screens still to draw, by Design, the one that changed last first.
type Arrived = Vec<(String, Vec<Job>)>;

pub(crate) fn start(app: AppHandle, mut startup: StartupGate) {
    if !cfg!(any(target_os = "macos", windows)) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        // Subscribed before the first look, so nothing that comes meanwhile is missed.
        let mut changed = wake::CHANGED.subscribe();
        startup.wait_staggered(std::time::Duration::ZERO).await;
        // What is there at the start is not new.
        let mut mark = None;
        loop {
            let dark = app
                .get_webview_window("main")
                .and_then(|window| window.theme().ok())
                == Some(Theme::Dark);
            match blocking(move || arrived(&*open_workspace()?, mark, dark)).await {
                Ok(Ok((next, designs))) => {
                    mark = Some(next);
                    // The last queued is drawn first.
                    for (artifact, screens) in designs.into_iter().rev() {
                        draw_ahead(&app, &artifact, screens);
                    }
                }
                Ok(Err(error)) => {
                    tracing::debug!(error_kind = error.kind().code(), "no pictures ahead");
                }
                Err(_) => return,
            }
            if changed.changed().await.is_err() {
                return;
            }
        }
    });
}

fn arrived(workspace: &Workspace, mark: Option<i64>, dark: bool) -> Result<(i64, Arrived), Error> {
    let (next, new) = workspace.design_arrivals(mark)?;
    if new.is_empty() || workspace.design_pictures_not_kept()?.is_some() {
        return Ok((next, Vec::new()));
    }
    let mut designs = Arrived::new();
    for (artifact, version) in new {
        match screens(workspace, &artifact, &version, dark) {
            Ok(screens) => designs.push((artifact, screens)),
            // It is asked for when somebody opens it.
            Err(error) => {
                tracing::debug!(error_kind = error.kind().code(), "no pictures ahead");
            }
        }
    }
    Ok((next, designs))
}

/// The screens of a version with no picture yet, in the order of its list.
fn screens(
    workspace: &Workspace,
    artifact: &str,
    version: &str,
    dark: bool,
) -> Result<Vec<Job>, Error> {
    let status = workspace.artifact_design(artifact, Some(version))?;
    let (ids, page) = match &status {
        ArtifactDesignStatus::Ready { design } => {
            let ids = design.screens.iter().flat_map(|screen| {
                let states = design
                    .states
                    .iter()
                    .filter(|state| state.screen == screen.id)
                    .map(|state| &state.id);
                std::iter::once(&screen.id).chain(states)
            });
            (ids.cloned().map(Some).collect(), None)
        }
        _ => (vec![None], workspace.design_first_page(artifact, version)?),
    };
    let mut wanted = Vec::new();
    for id in ids {
        let Some(screen) = job(
            status.clone(),
            page.clone(),
            artifact.to_owned(),
            version.to_owned(),
            id.as_deref(),
            WIDTH,
            dark,
        ) else {
            continue;
        };
        if workspace
            .design_picture(artifact, version, &screen.key)?
            .is_none()
        {
            wanted.push(screen);
        }
    }
    Ok(wanted)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use ticketd_core::{ArtifactSource, ArtifactType, NewArtifact, NewArtifactMember, Workspace};

    use super::arrived;

    #[test]
    fn a_new_versions_screens_are_wanted_in_the_order_of_its_list_and_only_once_kept_none() {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
        let (mark, none) = arrived(&workspace, None, false).unwrap();
        assert!(none.is_empty());
        let list = r#"{"screens":[
            {"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"},
            {"id":"pay","title":"Pay","size":{"width":390,"height":844},"file":"pay.html"}],
            "states":[{"id":"declined","title":"Declined","screen":"bag","file":"bag.html","hash":"no"}]}"#;
        let members = [
            ("ticketd-design.json", list),
            ("bag.html", "bag"),
            ("pay.html", "pay"),
        ]
        .map(|(name, contents)| {
            let path = folder.path().join(name);
            std::fs::write(&path, contents).unwrap();
            NewArtifactMember {
                name: None,
                role: "page".into(),
                source: ArtifactSource::Path(path),
            }
        });
        let saved = workspace
            .save_artifact(
                "save",
                NewArtifact {
                    title: "Checkout".into(),
                    summary: None,
                    artifact_type: ArtifactType::Design,
                    members: members.into(),
                    primary: Some("bag.html".into()),
                    agent: None,
                    alternative_of: None,
                    note: None,
                },
            )
            .unwrap();

        let (next, designs) = arrived(&workspace, Some(mark), true).unwrap();

        let [(artifact, screens)] = designs.as_slice() else {
            panic!("expected one Design");
        };
        assert_eq!(artifact, &saved.id);
        let wanted: Vec<_> = screens
            .iter()
            .map(|job| (job.key.screen.as_str(), job.key.width, job.key.dark))
            .collect();
        assert_eq!(
            wanted,
            [
                ("bag", 200, true),
                ("declined", 200, true),
                ("pay", 200, true)
            ]
        );

        // A picture that is kept is not drawn again.
        let (_, session) = workspace
            .open_artifact_html_preview(&saved.id, &saved.version.id)
            .unwrap();
        assert!(
            session
                .keep_picture(&workspace, &screens[0].key, b"png")
                .unwrap()
        );
        let (_, again) = arrived(&workspace, Some(mark), true).unwrap();
        assert_eq!(again[0].1.len(), 2);
        assert!(arrived(&workspace, Some(next), true).unwrap().1.is_empty());
    }
}
