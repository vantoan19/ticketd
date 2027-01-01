import { useContext } from "react";
import { FailureState } from "@/components/ui/failure-alert";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { useRead } from "@/lib/workspace-reads";
import { ArtifactFilePreview } from "../ArtifactFilePreview";
import { artifactPresentationRead } from "../artifact-viewer-reads";
import { PreviewDiscussionContext } from "../preview-discussion";
import { ViewerNotice } from "../ViewerNotice";
import type { MemberViewerProps } from "../viewer-place";
import "../viewer-notice.css";
import { Slides } from "./Slides";

/** A read-only deck of one exact version. */
export function PresentationViewer({
  artifactId,
  versionId,
  file,
  entry,
  onPlace,
}: MemberViewerProps) {
  const discussion = useContext(PreviewDiscussionContext);
  const read = useRead(artifactPresentationRead, {
    artifactId,
    versionId,
    member: file.name,
  });
  const content = read.value;
  if (!content)
    return read.failure ? (
      <FailureState failure={read.failure} onRetry={read.retry} />
    ) : (
      <PreviewLoading />
    );
  if (content.kind === "unreadable")
    return (
      <>
        <ViewerNotice>{content.reason}</ViewerNotice>
        <ArtifactFilePreview file={file} />
      </>
    );
  return (
    <Slides
      key={JSON.stringify(entry)}
      name={file.name}
      entry={entry}
      onPlace={onPlace}
      discussion={discussion}
      renderOriginal={() => <ArtifactFilePreview file={file} />}
      deck={content.deck}
    />
  );
}
