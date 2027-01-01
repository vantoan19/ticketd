import {
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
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
import { useChanges } from "./changes/use-changes";
import { useMovedPins } from "./changes/pin-moves";
import { useCanvasComments } from "./comments/use-canvas-comments";
import { useDesignPreview } from "./use-design";
import { DESIGN_SLOTS } from "./versions/slots";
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

/** Longer without another version, and the one shown is the one wanted. */
const REST_MS = 250;

function useSettled<T>(value: T, after: number) {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), after);
    return () => clearTimeout(timer);
  }, [value, after]);
  return settled;
}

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
  // Walking the versions passes many of them; only where you stop is loaded.
  const settled = useSettled(versionId, REST_MS);
  const { preview, retry } = useDesignPreview(artifactId, versionId, settled);
  const ready =
    preview.state !== "loading" &&
    preview.state !== "failed" &&
    preview.status.status === "ready";
  const onFacts = discussion?.onFacts;
  // The version on the canvas; the one asked for may still be read.
  const drawn = "versionId" in preview ? preview.versionId : versionId;
  const stored = drawn !== settled;
  // One object for one version: every screen draws again when it changes.
  const pictures = useMemo(
    () => ({ artifactId, versionId: drawn, stored }),
    [artifactId, drawn, stored],
  );
  const saved =
    preview.state !== "loading" &&
    preview.state !== "failed" &&
    preview.status.status === "ready"
      ? preview.status.design
      : null;
  const hand = useHand({
    artifactId,
    versionId: drawn,
    design: saved,
    old,
  });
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
    versionId: drawn,
    design: saved,
    session,
    old,
  });
  const moved = useMovedPins(drawn, discussion?.marks);
  const comments = useCanvasComments({
    artifactId,
    versionId: drawn,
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
      ...DESIGN_SLOTS,
      overRight: (
        <>
          {DESIGN_SLOTS.overRight}
          <ReviewPanel
            onComment={
              member && design && commentable
                ? (choice) =>
                    keepAsComment(
                      { artifactId, versionId: drawn, member, design },
                      choice,
                    )
                : undefined
            }
          />
        </>
      ),
    }),
    [commentable, member, artifactId, drawn, design],
  );
  // A box opened on one version does not follow to another.
  const { close } = comments.context;
  useEffect(() => close, [close, drawn]);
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
      // The canvas keeps its place from one version to the next.
      key={artifactId}
      version={drawn}
      old={old}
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
              versionId={drawn}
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
