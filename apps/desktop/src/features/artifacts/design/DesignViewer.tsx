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
import { useCanvasComments } from "./comments/use-canvas-comments";
import { useDesignPreview } from "./use-design";
import { DESIGN_SLOTS, PLAIN_SLOTS } from "./versions/slots";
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
  const comments = useCanvasComments({
    artifactId,
    versionId: drawn,
    member,
    design:
      preview.state === "loading" || preview.state === "failed"
        ? null
        : preview.status.status === "ready"
          ? preview.status.design
          : null,
    marks: discussion?.marks,
    old,
  });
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
  const { status, session } = preview;
  if (status.status !== "ready" || !status.design.screens.length)
    return <>{fallback}</>;
  const board = (
    <DesignBoard
      // The canvas keeps its place from one version to the next.
      key={artifactId}
      version={drawn}
      old={old}
      design={status.design}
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
      slots={comments.marks ? DESIGN_SLOTS : PLAIN_SLOTS}
    />
  );
  return (
    <CommentsContext.Provider value={comments.marks ? comments.context : null}>
      {board}
    </CommentsContext.Provider>
  );
}
