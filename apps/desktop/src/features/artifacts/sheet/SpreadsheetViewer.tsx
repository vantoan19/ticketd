import { useContext, useMemo } from "react";
import { FailureState } from "@/components/ui/failure-alert";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { useRead } from "@/lib/workspace-reads";
import { ArtifactFilePreview } from "../ArtifactFilePreview";
import { artifactSpreadsheetRead } from "../artifact-viewer-reads";
import { PreviewDiscussionContext } from "../preview-discussion";
import { ViewerNotice } from "../ViewerNotice";
import type { MemberViewerProps } from "../viewer-place";
import "../viewer-notice.css";
import { Sheets } from "./Sheets";
import { sheetsOf } from "./sheet-model";

/** A read-only workbook or table of one exact version. */
export function SpreadsheetViewer({
  artifactId,
  versionId,
  file,
  entry,
  onPlace,
}: MemberViewerProps) {
  const discussion = useContext(PreviewDiscussionContext);
  const read = useRead(artifactSpreadsheetRead, {
    artifactId,
    versionId,
    member: file.name,
  });
  const content = read.value;
  // Kept while the content is the same: the grid takes a new sheet as one just opened.
  const sheets = useMemo(
    () =>
      !content || content.kind === "unreadable"
        ? null
        : sheetsOf(content, file.filename),
    [content, file.filename],
  );
  if (!content)
    return read.failure ? (
      <FailureState failure={read.failure} onRetry={read.retry} />
    ) : (
      <PreviewLoading />
    );
  if (!sheets?.length)
    return (
      <>
        <ViewerNotice>
          {content.kind === "unreadable"
            ? content.reason
            : "This file can’t be shown as a table."}
        </ViewerNotice>
        <ArtifactFilePreview file={file} />
      </>
    );
  return (
    <Sheets
      key={JSON.stringify(entry)}
      name={file.name}
      entry={entry}
      onPlace={onPlace}
      discussion={discussion}
      renderOriginal={() => <ArtifactFilePreview file={file} />}
      sheets={sheets}
    />
  );
}
