import { useContext, useEffect, useMemo, type ReactNode } from "react";
import { FailureState } from "@/components/ui/failure-alert";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { PreviewDiscussionContext } from "../preview-discussion";
import { DesignBoard, type DesignBoardProps } from "./canvas/DesignBoard";
import { CommentsContext } from "./comments/context";
import { useCanvasComments } from "./comments/use-canvas-comments";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { COMMENT_AND_WORK_SLOTS, WORK_SLOTS } from "./work/slots";
import { useUnfinished } from "./work/use-unfinished";
import { DesignWorkProvider } from "./work/use-design-work";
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
export function DesignViewer(props: DesignViewerProps) {
  const { artifactId, versionId } = props;
  const preview = useDesignPreview(artifactId, versionId);
  const found =
    preview.preview.state === "loading" || preview.preview.state === "failed"
      ? null
      : preview.preview.status.status === "ready"
        ? preview.preview.status.design
        : null;
  const titles = useMemo(() => titlesOf(found), [found]);
  // Around the whole viewer: what is typed goes to whoever is at work.
  return (
    <DesignWorkProvider
      artifactId={found?.screens.length ? artifactId : null}
      versionId={versionId}
      titles={titles}
    >
      <Viewed {...props} {...preview} />
    </DesignWorkProvider>
  );
}

function Viewed({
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
  preview,
  retry,
}: DesignViewerProps & ReturnType<typeof useDesignPreview>) {
  const discussion = useContext(PreviewDiscussionContext);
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
  const comments = useCanvasComments({
    artifactId,
    versionId,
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
    <WorkBoard
      // The view stays when a version is saved; another Design starts over.
      key={artifactId}
      design={status.design}
      session={session}
      pictures={pictures}
      zip={!!member?.toLowerCase().endsWith(".zip")}
      incomplete={incomplete}
      playHint={playHint}
      screen={screen}
      flow={flow}
      onScreen={onScreen}
      page={page}
      onPage={onPage}
      marks={comments.marks}
      slots={comments.marks ? COMMENT_AND_WORK_SLOTS : WORK_SLOTS}
      current={!old}
    />
  );
  return (
    <CommentsContext.Provider value={comments.marks ? comments.context : null}>
      {board}
    </CommentsContext.Provider>
  );
}

const titlesOf = (design: ArtifactDesign | null) =>
  new Map(
    [...(design?.screens ?? []), ...(design?.states ?? [])].map(
      ({ id, title }) => [id, title],
    ),
  );

/** The board of a version, with what an Agent has made of it so far on top. */
function WorkBoard({
  current,
  design,
  ...board
}: DesignBoardProps & { current: boolean }) {
  const unfinished = useUnfinished(design);
  const shown = current ? unfinished : null;
  return (
    <DesignBoard
      {...board}
      design={shown?.design ?? design}
      handed={shown ?? undefined}
    />
  );
}
