import {
  useCallback,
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
import { COMMENT_SLOTS } from "./comments/slots";
import { HandContext } from "./hand/context";
import { useHand } from "./hand/use-hand";
import { keepAsComment } from "./hand/as-comment";
import { ReviewPanel } from "./hand/ReviewPanel";
import type { CanvasSlots } from "./canvas/canvas-context";
import { createTweakStore, TweakContext } from "./tweaks/context";
import { TweaksButton, TweaksPanel } from "./tweaks/Tweaks";
import { useCanvasComments } from "./comments/use-canvas-comments";
import { useDesignPreview } from "./use-design";
import "./canvas/canvas.css";
import "./comments/comments.css";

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
      values: hand.values,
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
      hand.values,
      hand.ask,
      hand.actions.undo,
      hand.actions.redo,
    ],
  );
  const comments = useCanvasComments({
    artifactId,
    versionId,
    member,
    design: hand.design,
    marks: discussion?.marks,
    old,
  });
  const { choices, reviewing } = hand.actions;
  const design = hand.design;
  const commentable = !!comments.marks;
  const [tweaks] = useState(createTweakStore);
  /** The screen whose controls are open. */
  const [tweaking, setTweaking] = useState<string | null>(null);
  const stopTweaking = useCallback(() => setTweaking(null), []);
  const reviewed = reviewing && choices.length > 0;
  const { keep, drop, values, writable } = hand;
  const slots = useMemo<CanvasSlots>(
    () => ({
      ...COMMENT_SLOTS,
      overRight: (
        <>
          {COMMENT_SLOTS.overRight}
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
      ...(writable &&
        design && {
          beforePlay: (at, closeOthers) => (
            <TweaksButton
              design={design}
              at={at}
              openAt={tweaking}
              onOpen={(screen) => {
                closeOthers();
                setTweaking(screen);
              }}
              onClose={stopTweaking}
            />
          ),
          overRightAt: (at, taken) =>
            at === tweaking &&
            at &&
            !taken &&
            !reviewed && (
              <TweaksPanel
                key={`${versionId}/${at}`}
                artifactId={artifactId}
                versionId={versionId}
                screen={at}
                design={design}
                values={values}
                keep={keep}
                drop={drop}
                onClose={stopTweaking}
              />
            ),
        }),
    }),
    [
      commentable,
      member,
      artifactId,
      versionId,
      design,
      writable,
      tweaking,
      stopTweaking,
      reviewed,
      values,
      keep,
      drop,
    ],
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
  const { status, session } = preview;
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
      reserve={reviewed || tweaking !== null}
    />
  );
  return (
    <CommentsContext.Provider value={comments.marks ? comments.context : null}>
      <HandContext.Provider value={hand.actions}>
        <TweakContext.Provider value={tweaks}>{canvas}</TweakContext.Provider>
      </HandContext.Provider>
    </CommentsContext.Provider>
  );
}
