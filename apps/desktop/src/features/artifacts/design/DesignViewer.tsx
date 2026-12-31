import { useContext, useEffect, useMemo, type ReactNode } from "react";
import { FailureState } from "@/components/ui/failure-alert";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { keepDesignPlace, type DesignLastPlace } from "../last-place";
import { PreviewDiscussionContext } from "../preview-discussion";
import { DesignBoard } from "./canvas/DesignBoard";
import { PicturePaneContext } from "./canvas/picture-pane";
import { CommentsContext } from "./comments/context";
import { COMMENT_SLOTS } from "./comments/slots";
import { useCanvasComments } from "./comments/use-canvas-comments";
import { SOLO_SCREEN, useSoloDesign } from "./SoloDesign";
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
  /** Where the person was in this Artifact, when nothing names a screen. */
  resume?: DesignLastPlace | undefined;
  /** Set when the version may be one page without a list; names its screen. */
  solo?: string | undefined;
};

const SOLO_PLACE: DesignLastPlace = {
  version: "",
  latest: true,
  screen: SOLO_SCREEN,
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
  resume,
  solo,
}: DesignViewerProps) {
  const discussion = useContext(PreviewDiscussionContext);
  const picture = useContext(PicturePaneContext);
  const { preview, retry } = useDesignPreview(
    artifactId,
    versionId,
    solo !== undefined,
  );
  const alone =
    solo !== undefined &&
    preview.state === "open" &&
    preview.status.status === "none" &&
    preview.session?.pages.length === 1;
  const {
    design: soloDesign,
    probe,
    setRoom: setSoloRoom,
  } = useSoloDesign(
    alone && preview.state === "open" ? preview.session : null,
    solo ?? "",
  );
  const ready =
    preview.state !== "loading" &&
    preview.state !== "failed" &&
    (preview.status.status === "ready" || alone);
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
          : (soloDesign ?? null),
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
  const listed = status.status === "ready" && status.design.screens.length > 0;
  if (!listed && !alone) return <>{fallback}</>;
  const design = listed
    ? (status as { design: ArtifactDesign }).design
    : soloDesign;
  if (!design)
    return (
      <div ref={setSoloRoom} className="design-viewer">
        <PreviewLoading />
        {probe}
      </div>
    );
  const board = (
    <DesignBoard
      key={`${artifactId}/${versionId}/${picture ? "picture" : ""}`}
      design={design}
      session={session}
      // Without a list there are no screen pictures to ask for.
      pictures={listed ? pictures : null}
      incomplete={incomplete}
      playHint={playHint}
      screen={screen}
      // One screen without a list is what it opens at.
      resume={listed ? resume : (resume ?? SOLO_PLACE)}
      onStay={(place) =>
        keepDesignPlace(artifactId, {
          version: versionId,
          latest: !old,
          ...place,
        })
      }
      flow={flow}
      onScreen={onScreen}
      page={page}
      onPage={onPage}
      marks={comments.marks}
      slots={comments.marks ? COMMENT_SLOTS : undefined}
    />
  );
  return (
    <CommentsContext.Provider value={comments.marks ? comments.context : null}>
      {board}
    </CommentsContext.Provider>
  );
}
