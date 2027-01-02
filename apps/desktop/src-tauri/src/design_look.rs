//! `design look`: draws screens of a Design into the Agent's scratchpad and says what
//! is wrong with them. Core takes the folder over and writes the pictures; this asks the
//! window for them, one at a time, within the time the app channel gives a command.

use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ticketd_chat_host::{CallerAdmission, caller_scratchpad};
use ticketd_core::{
    ArtifactAttemptHtmlSession, ArtifactHtmlSession, DesignCommand, DesignLook, DesignLookPages,
    DesignLookScreen, DesignLooked, DesignPartFound, DesignSeen, DrawnPage, Error, Workspace,
    design_faults, design_part,
};
use ticketd_webview_snapshot::{Looked, Missed, Shot};

use crate::command_dispatch::blocking;
use crate::design_pictures::address;
use crate::html_preview::ANCHOR;
use crate::html_preview::{PreviewHost, PreviewSession};
use crate::terminal::registry::OpenWorkspaceFn;

/// One screen for the window to draw.
pub(crate) struct Drawing {
    /// The Design whose page it is: a window that drew another's is not used.
    pub(crate) design: String,
    pub(crate) shot: Shot,
    /// Whether the preview answered with the page, asked once it has drawn.
    pub(crate) served: Box<dyn Fn() -> bool + Send + Sync>,
}

/// What draws one screen. Tests stand one in for the window.
pub(crate) type Camera = Arc<
    dyn Fn(Drawing) -> Pin<Box<dyn Future<Output = Result<Looked, Missed>> + Send>> + Send + Sync,
>;

/// What one answer may take of the app channel's 100 seconds and 2 MiB.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// No further screen is started after this.
    pub(crate) start_within: Duration,
    /// A screen not drawn by then is left for the next answer.
    pub(crate) answer_within: Duration,
    pub(crate) answer_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            start_within: Duration::from_secs(70),
            answer_within: Duration::from_secs(80),
            answer_bytes: 1536 * 1024,
        }
    }
}

/// The widest picture. An Agent has to read small text in it.
const WIDEST: u32 = 1600;
const LARGEST_VIEWPORT: u32 = 4096;
/// This many screens the window itself failed on, and none drawn before, mean it does
/// not draw at all. A page that only takes too long is that page's own trouble.
const GIVE_UP: usize = 2;

const REMOVED: &str = "A File of the Design was removed while it was drawn, so there is no \
                       picture. Look again.";

/// The pages of one answer, read as the window asks for them.
#[derive(Clone)]
enum Pages {
    Version(Arc<ArtifactHtmlSession>),
    Attempt(Arc<ArtifactAttemptHtmlSession>),
}

impl Pages {
    fn readable(&self, workspace: &Workspace, file: &str) -> Result<(), Error> {
        match self {
            Self::Version(session) => session.read(file).map(drop),
            Self::Attempt(session) => session.read(workspace, file).map(drop),
        }
    }

    /// Whether the Design holds `path` but its bytes are not on this computer yet.
    fn awaits(&self, workspace: &Workspace, path: &str) -> bool {
        match self {
            Self::Version(session) => session.awaits(path),
            Self::Attempt(session) => session.awaits(workspace, path),
        }
    }

    fn hand_over(
        &self,
        workspace: &Workspace,
        screen: &DesignLookScreen,
        png: &[u8],
    ) -> Result<bool, Error> {
        match self {
            Self::Version(session) => session.hand_over_picture(workspace, &screen.picture, png),
            Self::Attempt(session) => session.hand_over_picture(workspace, &screen.picture, png),
        }
    }
}

pub(crate) struct Looker {
    pub(crate) previews: PreviewHost,
    pub(crate) camera: Option<Camera>,
    pub(crate) limits: Limits,
}

impl Looker {
    pub(crate) fn new(camera: Option<Camera>) -> Self {
        Self {
            previews: PreviewHost::for_pictures(),
            camera,
            limits: Limits::default(),
        }
    }

    pub(crate) async fn look(
        &self,
        open_workspace: OpenWorkspaceFn,
        caller: CallerAdmission,
        command: DesignCommand,
    ) -> Result<DesignLooked, Error> {
        let started = Instant::now();
        let DesignCommand::Look {
            design,
            screens,
            version,
            dark,
        } = command
        else {
            return Err(Error::Artifact("not a look at a Design".into()));
        };
        let caller = Arc::new(caller);
        let plan = {
            let (open_workspace, caller) = (open_workspace.clone(), Arc::clone(&caller));
            off_the_runtime(move || {
                let mut workspace = open_workspace()?;
                let identity = caller.identity();
                let scratchpad =
                    caller_scratchpad(&workspace, &identity.chat_id, identity.run_id.is_some())
                        .ok_or_else(|| Error::Artifact("this session has no scratchpad".into()))?;
                workspace.design_look(
                    &design,
                    &screens,
                    version.as_deref(),
                    dark,
                    &caller.caller(),
                    &scratchpad,
                    &|| still_there(&caller),
                )
            })
            .await?
        };
        let Some(camera) = &self.camera else {
            return Ok(DesignLooked::without_pictures(
                plan,
                "this computer cannot draw them.",
            ));
        };
        let Some(pages) = plan.pages.clone().filter(|_| !plan.screens.is_empty()) else {
            return Ok(DesignLooked {
                artifact_id: plan.artifact_id,
                screens: Vec::new(),
                list: plan.list,
                next: Vec::new(),
                note: plan.note,
            });
        };
        let (preview, pages) = self
            .open_pages(&open_workspace, &plan.artifact_id, pages)
            .await?;
        let answer = self
            .draw(
                camera,
                (&preview, &pages),
                plan,
                dark,
                started,
                (&open_workspace, &caller),
            )
            .await;
        self.previews.close(&preview.token);
        answer
    }

    /// Where on the saved page of a screen the words of a part stand, read from the
    /// drawn page. None where it cannot be drawn or the words are not there just once.
    pub(crate) async fn find_part(
        &self,
        open_workspace: OpenWorkspaceFn,
        design: String,
        screen: String,
        part: &str,
    ) -> Option<DesignPartFound> {
        let camera = self.camera.as_ref()?;
        let page = {
            let open_workspace = open_workspace.clone();
            off_the_runtime(move || open_workspace()?.design_part_page(&design, &screen))
                .await
                .ok()
                .flatten()?
        };
        let (preview, _pages) = self
            .open_pages(
                &open_workspace,
                &page.artifact_id,
                DesignLookPages::Version(page.version_id.clone()),
            )
            .await
            .ok()?;
        let viewport = (
            page.width.clamp(1, LARGEST_VIEWPORT),
            page.height.clamp(1, LARGEST_VIEWPORT),
        );
        let found = match address(&preview, &page.destination) {
            Some(url) => {
                let shot = Shot {
                    url,
                    viewport,
                    width: page.width.clamp(64, WIDEST),
                    dark: false,
                    // The names a person picks a part by, from the code that the app's
                    // own page reads them with.
                    read: Some(format!(
                        "(() => {{ {ANCHOR}; return previewAnchors(document).targets(); }})()"
                    )),
                };
                self.previews.begin_draw(&preview.token);
                let drawing = Drawing {
                    design: page.artifact_id.clone(),
                    shot,
                    served: self.previews.served_check(&preview.token),
                };
                tokio::time::timeout(self.limits.start_within, camera(drawing))
                    .await
                    .ok()
                    .and_then(Result::ok)
            }
            None => None,
        };
        self.previews.close(&preview.token);
        design_part(&found?.report, part, viewport)
    }

    async fn open_pages(
        &self,
        open_workspace: &OpenWorkspaceFn,
        artifact: &str,
        pages: DesignLookPages,
    ) -> Result<(PreviewSession, Pages), Error> {
        let open = {
            let open_workspace = open_workspace.clone();
            move || open_workspace()
        };
        match pages {
            DesignLookPages::Version(version) => self
                .previews
                .open_for_pictures(open, artifact.to_owned(), version)
                .await
                .map(|(preview, session)| (preview, Pages::Version(session))),
            DesignLookPages::Attempt(attempt) => self
                .previews
                .open_attempt_for_pictures(open, attempt)
                .await
                .map(|(preview, session)| (preview, Pages::Attempt(session))),
        }
        .map_err(|failure| Error::Artifact(failure.message))
    }

    async fn draw(
        &self,
        camera: &Camera,
        (preview, pages): (&PreviewSession, &Pages),
        plan: DesignLook,
        dark: bool,
        started: Instant,
        (open_workspace, caller): (&OpenWorkspaceFn, &Arc<CallerAdmission>),
    ) -> Result<DesignLooked, Error> {
        let base = format!("{}/p/{}/", preview.origin, preview.token);
        let mut seen: Vec<DesignSeen> = Vec::new();
        let mut size = 0;
        let mut undrawn = 0;
        let mut drawn = 0;
        let mut next = plan.screens.iter();
        let mut left = Vec::new();
        for screen in next.by_ref() {
            // A turn that was stopped gets no more pictures.
            still_there(caller)?;
            let elapsed = started.elapsed();
            let time = self.limits.answer_within.saturating_sub(elapsed);
            if !seen.is_empty()
                && (elapsed >= self.limits.start_within || size >= self.limits.answer_bytes)
            {
                left.push(screen.id.clone());
                break;
            }
            let readable = {
                let (pages, open) = (pages.clone(), open_workspace.clone());
                let file = screen.destination.file.clone();
                off_the_runtime(move || {
                    let workspace = open()?;
                    Ok(match pages.readable(&workspace, &file) {
                        Err(_) if pages.awaits(&workspace, &file) => {
                            Err("the page has not arrived on this computer yet")
                        }
                        Err(error) => Err(unreadable(&error)),
                        Ok(()) => Ok(()),
                    })
                })
                .await?
            };
            let looked = match (readable, address(preview, &screen.destination)) {
                (Ok(()), Some(url)) => {
                    let shot = Shot {
                        url,
                        viewport: (
                            screen.width.clamp(1, LARGEST_VIEWPORT),
                            screen.height.clamp(1, LARGEST_VIEWPORT),
                        ),
                        width: screen.width.clamp(64, WIDEST),
                        dark,
                        read: None,
                    };
                    self.previews.begin_draw(&preview.token);
                    let drawing = Drawing {
                        design: plan.artifact_id.clone(),
                        shot,
                        served: self.previews.served_check(&preview.token),
                    };
                    match tokio::time::timeout(time, camera(drawing)).await {
                        Ok(looked) => looked,
                        Err(_) => {
                            left.push(screen.id.clone());
                            break;
                        }
                    }
                }
                (Err(why), _) => Err(Missed::NotDrawn(why)),
                (_, None) => Err(Missed::NotDrawn("the page has no address")),
            };
            let not_found = self.previews.take_missing(&preview.token);
            let one = match looked {
                Ok(looked) => {
                    drawn += 1;
                    let awaited = {
                        let (pages, open) = (pages.clone(), open_workspace.clone());
                        let asked = not_found.clone();
                        off_the_runtime(move || {
                            let workspace = open()?;
                            Ok(asked
                                .into_iter()
                                .filter(|path| pages.awaits(&workspace, path))
                                .collect::<Vec<_>>())
                        })
                        .await?
                    };
                    let faults = design_faults(DrawnPage {
                        page: &screen.destination.file,
                        width: screen.width,
                        base: &base,
                        report: &looked.report,
                        one_color: looked.one_color,
                        not_found: &not_found,
                        awaited: &awaited,
                    });
                    let written = {
                        let (pages, open) = (pages.clone(), open_workspace.clone());
                        let screen = screen.clone();
                        off_the_runtime(move || pages.hand_over(&*open()?, &screen, &looked.png))
                            .await?
                    };
                    if !written {
                        return Ok(removed(plan, &seen));
                    }
                    DesignSeen {
                        id: screen.id.clone(),
                        picture: Some(screen.picture.clone()),
                        faults,
                        not_drawn: None,
                    }
                }
                Err(missed) => {
                    undrawn += usize::from(matches!(
                        missed,
                        Missed::NotDrawn("drawing" | "hidden" | "no snapshot") | Missed::Failed(_)
                    ));
                    if drawn == 0 && undrawn == GIVE_UP {
                        return Ok(DesignLooked::without_pictures(
                            plan,
                            "the window that draws them shows nothing now; a locked screen can \
                             do that.",
                        ));
                    }
                    DesignSeen {
                        id: screen.id.clone(),
                        picture: None,
                        faults: Vec::new(),
                        not_drawn: Some(missed.to_string()),
                    }
                }
            };
            size += serde_json::to_string(&one)?.len();
            seen.push(one);
        }
        left.extend(next.map(|screen| screen.id.clone()));
        Ok(DesignLooked {
            artifact_id: plan.artifact_id,
            screens: seen,
            list: plan.list,
            next: left,
            note: plan.note,
        })
    }
}

/// Why a page could not be read, without passing on what names it.
fn unreadable(error: &Error) -> &'static str {
    tracing::debug!(error_kind = error.kind().code(), "could not read a page");
    "the page could not be read"
}

/// No picture of a removed File stays behind, the ones drawn before it noticed included.
fn removed(plan: DesignLook, seen: &[DesignSeen]) -> DesignLooked {
    for picture in seen.iter().filter_map(|one| one.picture.as_ref()) {
        if let Err(error) = std::fs::remove_file(picture) {
            tracing::warn!(error_kind = ?error.kind(), "could not remove a picture");
        }
    }
    DesignLooked {
        artifact_id: plan.artifact_id,
        screens: Vec::new(),
        list: plan.list,
        next: Vec::new(),
        note: Some(REMOVED.to_owned()),
    }
}

fn still_there(caller: &CallerAdmission) -> Result<(), Error> {
    caller
        .check()
        .map_err(|error| Error::Artifact(error.to_string()))
}

async fn off_the_runtime<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    blocking(work)
        .await
        .map_err(|_| Error::Artifact("Could not process the Design.".into()))?
}
