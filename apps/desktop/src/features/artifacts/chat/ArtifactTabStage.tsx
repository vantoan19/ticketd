import { useCallback, useContext, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { LAYER, useBackLayer } from "@/lib/back-layers";
import { artifacts } from "@/lib/api/artifacts";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import type { ArtifactView } from "@/lib/api/artifacts";
import { skip, useRead } from "@/lib/workspace-reads";
import { ArtifactDetails } from "../ArtifactDetails";
import { ArtifactStage } from "../ArtifactStage";
import { artifactRead, artifactVersionsRead } from "../artifact-reads";
import { followsCurrent, typeIcons } from "../artifact-words";
import { useArtifactDiscussions } from "../discussion/use-artifact-discussions";
import { useContainerWidth } from "@/features/tabs/use-container-width";
import { MissingFilesContext, useMissingFiles } from "../use-missing-files";
import { useShownPlace } from "../use-shown-place";
import { useArtifactWrite } from "../use-artifact-write";
import { useResumeVersion } from "../use-resume-version";
import { ArtifactComparison } from "../compare/ArtifactComparison";
import { comparedFile, comparisonStart } from "../compare/compare-model";
import { DesignMenu } from "../design/DesignMenu";
import { BesideChatContext, showBeside } from "../design/comments/beside";
import { CanvasHeaderContext } from "../design/canvas/header";
import { useCanvasHeader } from "../design/canvas/use-header";
import { TimeLineContext } from "../design/versions/context";
import { useTimeLine } from "../design/versions/use-time-line";
import { EarlierVersion } from "../history/EarlierVersion";
import { HistoryDialogs, type HistoryDialog } from "../history/HistoryDialogs";
import { VersionButton } from "../history/VersionButton";
import { tellApart } from "../history/history-words";
import { MemberFile } from "../MemberFile";
import { PreviewDiscussionContext } from "../preview-discussion";
import { RefreshFailed } from "../RefreshFailed";
import type { ViewerPlace } from "../viewer-place";
import { NewerDesign } from "../writing/NewerDesign";
import {
  artifactAttemptRead,
  artifactAttemptsRead,
} from "../writing/writing-reads";
import {
  ArtifactPageNavigation,
  type ArtifactTabRequest,
} from "./artifact-open";
import { artifactCardRead } from "./chat-artifact-reads";
import "../artifacts.css";
import "./chat-artifacts.css";

type Props = {
  id: string;
  /** The version this tab shows; absent follows current. */
  version?: string | undefined;
  title?: string | undefined;
  /** False while the tab is kept mounted out of view. */
  active: boolean;
  /** Changes what this tab shows, and nothing else. */
  onVersion: (version: string | null) => void;
  onUpdateTitle?: ((title: string) => void) | undefined;
  onOpenArtifact?: ((request: ArtifactTabRequest) => void) | undefined;
};

function VersionMenu({
  view,
  onVersion,
  onExpand,
}: {
  view: ArtifactView;
  onVersion: Props["onVersion"];
  /** Opens this version on the Artifacts page; absent where there is none. */
  onExpand?: (() => void) | undefined;
}) {
  const versions = useRead(artifactVersionsRead, view.id);
  const all = versions.value ?? [];
  const saved = all.filter((each) => each.draft_base === null);
  const name = (number: number, id: string) => {
    const found = all.find((each) => each.id === id);
    const apart = found && tellApart(found, all);
    return `v${number}${apart ? ` · ${apart}` : ""}`;
  };
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="artifact-bar-button is-version"
          aria-label={`Version ${view.number}`}
        >
          {name(view.number, view.version_id)}
          <DesktopIcon name="ChevronDown" size={12} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        <DropdownMenuRadioGroup
          value={view.version_id}
          onValueChange={(id) =>
            onVersion(followsCurrent(view, id) ? null : id)
          }
        >
          {saved.map((each) => (
            <DropdownMenuRadioItem key={each.id} value={each.id}>
              {name(each.number, each.id)}
              {followsCurrent(view, each.id) && " · Current"}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        {onExpand && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={onExpand}>
              <DesktopIcon name="Maximize2" />
              Open in Artifacts
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** The panel and a canvas as wide as it. */
const TALK_BESIDE = 760;

/** An Artifact in a tab beside a Chat, ticket or Plan. */
export function ArtifactTabStage({
  id,
  version,
  title,
  active,
  onVersion,
  onUpdateTitle,
  onOpenArtifact,
}: Props) {
  const view = useRead(
    artifactRead,
    { id, version: version ?? null },
    { keepPreviousData: true },
  );
  const shown = view.value;
  // Failed Design saves are kept as attempts, separate from the saved versions.
  const currentDesign =
    shown?.id === id &&
    shown.artifact_type === "design" &&
    shown.version_id === shown.current_version_id;
  const attempts = useRead(artifactAttemptsRead, currentDesign ? id : skip);
  const conflicts = attempts.value?.filter(
    (attempt) =>
      attempt.reason === "save_failed" &&
      attempt.error_code === "newer_version" &&
      attempt.starting_version_id !== shown?.current_version_id,
  );
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const review = currentDesign
    ? conflicts?.find((attempt) => !dismissed.has(attempt.id))?.id
    : undefined;
  const hasConflict = currentDesign && Boolean(conflicts?.length);
  const attempt = useRead(artifactAttemptRead, review ?? skip);
  const detail = attempt.value;
  const recoveryRead = attempts.failure ? attempts : attempt;
  const recovery =
    detail?.design && detail.id === review && detail.reason === "save_failed"
      ? { ...detail, design: detail.design }
      : null;
  const cover = useRead(
    artifactCardRead,
    shown ? { id, version: shown.version_id } : skip,
  );
  const page = useContext(ArtifactPageNavigation);
  const ticket = useContext(TicketNavigation);
  const plan = useContext(PlanNavigation);
  const openDocument = useContext(DocumentNavigation);
  // Details and Discussion take the same place, so one is open at most.
  const [panel, setPanel] = useState<"details" | "discussion" | null>(null);
  const at = useShownPlace(shown);
  const { member } = at;
  const place = useRef<ViewerPlace | undefined>(undefined);
  const detailsButton = useRef<HTMLButtonElement>(null);
  const closeDetails = () => {
    flushSync(() => setPanel(null));
    (detailsButton.current ?? menuButton.current)?.focus();
  };

  const choose = (next: string | null) => {
    at.reset();
    onVersion(next);
  };
  const openPage = (more: { expanded?: boolean; choose?: boolean }) =>
    page?.({
      id,
      version: version ?? null,
      entry: place.current,
      ...more,
    });
  // Wide enough, a Design's conversation stands beside its canvas.
  const { connect, width } = useContainerWidth();
  const sideBySide = shown?.artifact_type === "design" && width >= TALK_BESIDE;
  const [versionsOpen, setVersionsOpen] = useState(false);
  const recoveryTarget = useRef<HTMLElement | null>(null);
  const revealFocus = useRef(false);
  const focusRecovery = useCallback(
    (element: HTMLElement | null) => {
      recoveryTarget.current = element;
      if (!element || !revealFocus.current) return;
      revealFocus.current = false;
      if (active) element.focus({ preventScroll: true });
    },
    [active],
  );
  const reviewSave = () => {
    revealFocus.current = true;
    flushSync(() => {
      if (!review) setDismissed(new Set());
      setPanel(null);
      setComparing(undefined);
      at.openMember(null);
    });
    if (recoveryRead.failure) void recoveryRead.retry();
    focusRecovery(recoveryTarget.current);
  };
  const discussion = useArtifactDiscussions({
    view: shown ?? null,
    member,
    cover: cover.value?.thumbnail ?? null,
    open: panel === "discussion",
    timeLine: versionsOpen,
    tab: {
      active,
      beside: sideBySide,
      onReviewSave: hasConflict && !sideBySide ? reviewSave : undefined,
    },
    onOpenChange: (open) => {
      if (open) setPanel("discussion");
      // Uncovered at once, so the button under the panel can take focus back.
      else
        flushSync(() => setPanel((now) => (now === "discussion" ? null : now)));
    },
    onOpenVersion: (artifactId, versionId) => {
      if (artifactId !== id) page?.({ id: artifactId, version: versionId });
      else if (shown)
        choose(followsCurrent(shown, versionId) ? null : versionId);
    },
    onReviewDraft: () => openPage({ choose: true }),
    onShowPlace: (spot) => {
      if (!shown) return;
      if (spot.versionId !== shown.version_id)
        onVersion(
          followsCurrent(shown, spot.versionId) ? null : spot.versionId,
        );
      at.goTo(spot);
    },
  });
  const missingFiles = useMissingFiles(shown);
  const [dialog, setDialog] = useState<HistoryDialog | null>(null);
  const timeLine = useTimeLine({
    view: shown,
    asked: versionsOpen,
    onAsked: setVersionsOpen,
    onVersion: choose,
    onDialog: setDialog,
    onSend: discussion.sendVersion,
    onExpand: page ? () => openPage({ expanded: true }) : undefined,
  });
  const canvas = useCanvasHeader();
  const { write } = useArtifactWrite();
  // A Design that opens following the newest version opens where it was.
  useResumeVersion(id, version !== undefined, shown, onVersion);
  const versions = useRead(artifactVersionsRead, shown ? id : skip).value;
  const start =
    shown &&
    comparisonStart(
      shown,
      comparedFile(
        shown,
        shown.files.find((each) => each.name === member && !each.primary),
      ),
      versions ?? [],
    );
  const [comparing, setComparing] = useState<string>();
  const comparedAt = `${id}~${shown?.version_id}~${member}`;
  const compared = comparing === comparedAt ? start : null;
  // A column lies over the tab, so Escape closes it before anything under it.
  const menuButton = useRef<HTMLButtonElement>(null);
  const closeColumn = () => {
    if (panel === "discussion") discussion.hide();
    else closeDetails();
  };
  useBackLayer(
    active && shown?.artifact_type === "design" && panel !== null,
    closeColumn,
    LAYER.column,
  );

  // Beside a Chat, this Design's comments wait in the Chat's box.
  const beside = useContext(BesideChatContext);
  const design =
    active && shown?.artifact_type === "design" ? shown : undefined;
  // An earlier version takes no comments, so the Chat's box hears nothing of it.
  const designVersion =
    design?.version_id === design?.current_version_id
      ? design?.version_id
      : undefined;
  const designTitle = design?.title;
  useEffect(() => {
    if (!beside || !designVersion) return;
    return showBeside(beside.box, {
      chatId: beside.chatId,
      artifactId: id,
      versionId: designVersion,
      title: designTitle ?? "this Design",
    });
  }, [beside, id, designVersion, designTitle]);

  const name = shown?.title;
  useEffect(() => {
    if (name && name !== title) onUpdateTitle?.(name);
  }, [name, title, onUpdateTitle]);

  if (!shown)
    return view.failure ? (
      <FailureState failure={view.failure} onRetry={() => void view.retry()} />
    ) : (
      <PreviewLoading />
    );

  const file = shown.files.find(
    (each) => each.name === member && !each.primary,
  );
  return (
    <section
      ref={connect}
      className="artifact-tab"
      data-discussion-beside={
        (sideBySide && panel === "discussion") || undefined
      }
      aria-label={shown.title}
      onKeyDown={(event) => {
        if (
          event.key !== "Escape" ||
          event.defaultPrevented ||
          shown.artifact_type !== "design" ||
          panel !== "details"
        )
          return;
        event.preventDefault();
        closeDetails();
      }}
    >
      <div
        className="artifact-tab-under"
        inert={
          panel !== null &&
          !discussion.aside &&
          !(sideBySide && panel === "discussion")
        }
      >
        <div className="artifact-tab-bar">
          {shown.artifact_type !== "design" && (
            <DesktopIcon name={typeIcons[shown.artifact_type]} />
          )}
          {canvas.all ? (
            <button
              type="button"
              className="artifact-tab-title design-title truncate"
              onClick={canvas.all}
            >
              {shown.title}
            </button>
          ) : (
            <span className="artifact-tab-title truncate">{shown.title}</span>
          )}
          {shown.artifact_type === "design" ? (
            <VersionButton
              view={shown}
              open={timeLine.open}
              onToggle={timeLine.toggle}
            />
          ) : (
            <VersionMenu
              view={shown}
              onVersion={choose}
              onExpand={page ? () => openPage({ expanded: true }) : undefined}
            />
          )}
          {shown.artifact_type === "design" && canvas.path}
          <span className="artifact-tab-space" />
          <span className="artifact-tab-actions">
            {shown.artifact_type === "design" && canvas.actions}
            {compared === null && discussion.button}
            {shown.artifact_type === "design" ? (
              <DesignMenu
                ref={menuButton}
                size="icon-compact"
                favorite={shown.favorite}
                onDetails={() => setPanel("details")}
                onReviewSave={hasConflict && !review ? reviewSave : undefined}
                onFavorite={() =>
                  void write(() =>
                    artifacts.setFavorite(shown.id, !shown.favorite),
                  )
                }
                compare={
                  start
                    ? {
                        on: compared !== null,
                        run: () => {
                          if (!compared) discussion.hide();
                          setComparing(compared ? undefined : comparedAt);
                        },
                      }
                    : undefined
                }
              />
            ) : (
              <IconButton
                ref={detailsButton}
                label="Artifact details"
                size="icon-compact"
                aria-pressed={panel === "details"}
                onClick={() => setPanel(panel === "details" ? null : "details")}
              >
                <DesktopIcon name="PanelRight" />
              </IconButton>
            )}
          </span>
          {shown.artifact_type === "design" && canvas.state}
        </div>
        {view.failure && <RefreshFailed onRetry={() => void view.retry()} />}
        {currentDesign && recoveryRead.failure && (
          <FailureAlert
            size="compact"
            failure={recoveryRead.failure}
            onRetry={() => void recoveryRead.retry()}
          />
        )}
        {!timeLine.line && (
          <EarlierVersion
            view={shown}
            narrow={false}
            historyOpen={false}
            onVersion={choose}
            onDialog={() => openPage({ choose: true })}
            onChoose={page ? () => openPage({ choose: true }) : undefined}
          />
        )}
        <MissingFilesContext value={missingFiles}>
          <PreviewDiscussionContext.Provider value={discussion.preview}>
            <CanvasHeaderContext.Provider
              value={shown.artifact_type === "design" ? canvas.header : null}
            >
              <div className="artifact-tab-stage">
                {compared ? (
                  <PreviewDiscussionContext.Provider value={null}>
                    <ArtifactComparison
                      key={shown.version_id}
                      view={shown}
                      start={compared}
                      versions={versions ?? []}
                    />
                  </PreviewDiscussionContext.Provider>
                ) : file ? (
                  <MemberFile
                    view={shown}
                    file={file}
                    onBack={() => at.openMember(null)}
                  />
                ) : (
                  <TimeLineContext.Provider value={timeLine.control}>
                    <NewerDesign
                      detail={recovery}
                      view={shown}
                      onFocusTarget={focusRecovery}
                      onLater={() => {
                        if (review)
                          setDismissed((ids) => new Set([...ids, review]));
                        menuButton.current?.focus();
                      }}
                      onSaved={(artifactId) => {
                        if (artifactId === id) {
                          if (version !== undefined) onVersion(null);
                        } else if (onOpenArtifact) {
                          onOpenArtifact({
                            id: artifactId,
                            version: null,
                            title: `${shown.title} alternative`,
                          });
                        } else {
                          page?.({ id: artifactId, version: null });
                        }
                      }}
                    >
                      <ArtifactStage
                        view={shown}
                        expanded={false}
                        entry={at.entry}
                        onPlace={(now) => {
                          place.current = now;
                        }}
                      />
                    </NewerDesign>
                  </TimeLineContext.Provider>
                )}
                {timeLine.line}
              </div>
            </CanvasHeaderContext.Provider>
          </PreviewDiscussionContext.Provider>
        </MissingFilesContext>
      </div>
      {discussion.panel}
      {discussion.dialog}
      {dialog && (
        <HistoryDialogs
          dialog={dialog}
          view={shown}
          cover={cover.value?.thumbnail ?? null}
          onVersion={choose}
          onOpenArtifact={(id) => page?.({ id, version: null })}
          onClose={() => setDialog(null)}
        />
      )}
      {panel === "details" && (
        <ArtifactDetails
          view={shown}
          cover={cover.value?.thumbnail ?? null}
          member={member}
          knownTags={[]}
          missingFiles={missingFiles}
          links={{
            ticket: (reference) => ticket?.(reference),
            plan: (planId) => plan?.(planId),
            document: (documentId) => openDocument?.(documentId),
          }}
          onKeepOpen={() => {}}
          onMember={(name) => {
            at.openMember(name);
            // They cover the File that was asked for.
            closeDetails();
          }}
          onVersion={choose}
          onHistory={() => openPage({ choose: true })}
          narrow
          onClose={closeDetails}
        />
      )}
    </section>
  );
}
