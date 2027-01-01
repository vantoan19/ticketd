import { useContext, useEffect, useMemo, type ReactNode } from "react";
import { FailureState } from "@/components/ui/failure-alert";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { PreviewDiscussionContext } from "../preview-discussion";
import { DesignBoard } from "./canvas/DesignBoard";
import { CommentsContext } from "./comments/context";
import { HandContext } from "./hand/context";
import { useHand } from "./hand/use-hand";
import { keepAsComment } from "./hand/as-comment";
import { ReviewPanel } from "./hand/ReviewPanel";
import type { CanvasSlots } from "./canvas/canvas-context";
import { ChangesContext } from "./changes/context";
import { PinProbe } from "./changes/PinProbe";
import { SLOTS } from "./changes/slots";
import { useChanges } from "./changes/use-changes";
import { useMovedPins } from "./changes/pin-moves";
import { useCanvasComments } from "./comments/use-canvas-comments";
import { useDesignPreview } from "./use-design";
import "./canvas/canvas.css";
import "./comments/comments.css";
import "./changes/changes.css";

export type DesignViewerProps = {
  artifactId: string;
  versionId: string;
  /** The ordinary preview, shown for a version with no usable list of screens. */
  fallback?: ReactNode;
  /** A File of this version is missing, so it cannot be played. */
  incomplete?: boolean;
  /** Why Play is off. */
  playHint?: string;
  /** The screen to open at; absent to see everything. */
  screen?: string | undefined;
  /** The flow it is read in. */
  flow?: string | undefined;
  /** The File the screens are in, where comments on them are read. */
  member?: string | undefined;
  /** The screen the person is at now. */
  onScreen?: ((id: string) => void) | undefined;
  /** The page to open at; absent for the first. */
  page?: string | undefined;
  onPage?: ((id: string) => void) | undefined;
  /** An older version: its comments are read, none are written. */
  old?: boolean;
};

/** A Design's screens, states and flows over the preview of one version. */
export function DesignViewer({
  artifactId,
  versionId,
  fallback,
  incomplete = false,
  playHint,
  screen,
  flow,
  member,
  onScreen,
  page,
  onPage,
  old = false,
}: DesignViewerProps) {
  const discussion = useContext(PreviewDiscussionContext);
  const { preview, retry } = useDesignPreview(artifactId, versionId);
  const ready =
    preview.state !== "loading" &&
    preview.state !== "failed" &&
    preview.status.status === "ready";
  const onFacts = discussion?.onFacts;
  // One object for one version: every screen draws again when it changes.
  const pictures = useMemo(
    () => ({ artifactId, versionId }),
    [artifactId, versionId],
  );
  const saved =
    preview.state !== "loading" &&
    preview.state !== "failed" &&
    preview.status.status === "ready"
      ? preview.status.design
      : null;
  const hand = useHand({ artifactId, versionId, design: saved, old });
  const board = useMemo(
    () => ({
      editable: hand.editable,
      writable: hand.writable,
      keep: hand.keep,
      propose: hand.propose,
      texts: hand.texts,
      ask: hand.ask,
      undo: hand.actions.undo,
      redo: hand.actions.redo,
    }),
    [
      hand.editable,
      hand.writable,
      hand.keep,
      hand.propose,
      hand.texts,
      hand.ask,
      hand.actions.undo,
      hand.actions.redo,
    ],
  );
  const session = preview.state === "open" ? preview.session : null;
  const changes = useChanges({
    artifactId,
    versionId,
    design: saved,
    session,
    old,
  });
  const moved = useMovedPins(versionId, discussion?.marks);
  const comments = useCanvasComments({
    artifactId,
    versionId,
    member,
    design: hand.design,
    marks: moved,
    old,
  });
  const { choices, reviewing } = hand.actions;
  const design = hand.design;
  const commentable = !!comments.marks;
  const slots = useMemo<CanvasSlots>(
    () => ({
      ...SLOTS,
      overRight: (
        <>
          {SLOTS.overRight}
          <ReviewPanel
            onComment={
              member && design && commentable
                ? (choice) =>
                    keepAsComment(
                      { artifactId, versionId, member, design },
                      choice,
                    )
                : undefined
            }
          />
        </>
      ),
    }),
    [commentable, member, artifactId, versionId, design],
  );
  useEffect(() => {
    if (ready && member)
      onFacts?.({ member, picture: false, places: null, exact: "design" });
  }, [onFacts, ready, member]);
  if (preview.state === "loading")
    return (
      <div className="design-viewer">
        <PreviewLoading />
      </div>
    );
  if (preview.state === "failed")
    return (
      <div className="design-viewer">
        <FailureState failure={preview.failure} onRetry={retry} />
      </div>
    );
  const { status } = preview;
  if (status.status !== "ready" || !status.design.screens.length)
    return <>{fallback}</>;
  const canvas = (
    <DesignBoard
      key={`${artifactId}/${versionId}`}
      design={hand.design ?? status.design}
      hand={board}
      session={session}
      pictures={pictures}
      incomplete={incomplete}
      playHint={playHint}
      screen={screen}
      flow={flow}
      onScreen={onScreen}
      page={page}
      onPage={onPage}
      marks={comments.marks}
      // The field stands for your unsaved edits too.
      slots={slots}
      reserve={reviewing && choices.length > 0}
    />
  );
  return (
    <CommentsContext.Provider value={comments.marks ? comments.context : null}>
      <HandContext.Provider value={hand.actions}>
        <ChangesContext.Provider value={comments.marks ? changes : null}>
          {canvas}
          {session && (
            <PinProbe
              versionId={versionId}
              design={status.design}
              session={session}
              pins={discussion?.marks?.older}
            />
          )}
        </ChangesContext.Provider>
      </HandContext.Provider>
    </CommentsContext.Provider>
  );
}
