import { useRef } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PreviewStage } from "@/features/attachments/PreviewStage";
import { usePreview } from "@/features/attachments/use-attachment-preview";
import { useHistoricalPreview } from "@/features/attachments/use-historical-preview";
import type { ArtifactFile } from "@/lib/api/artifacts";
import { fileIcon } from "./artifact-words";

/** One exact File of a version, in the Files preview stages. */
export function ArtifactFilePreview({
  file,
  focusable = false,
}: {
  file: ArtifactFile;
  /** The stage is a tab stop with its own zoom keys. */
  focusable?: boolean;
}) {
  const [fileId, revision] = file.target?.split("~") ?? [];
  if (!fileId || !revision || file.missing !== null)
    return (
      <div className="artifact-unavailable">
        <DesktopIcon name={fileIcon(file.filename)} size={24} />
        <b>{file.filename} is unavailable</b>
      </div>
    );
  return (
    <ExactPreview
      key={file.target}
      fileId={fileId}
      revision={revision}
      filename={file.filename}
      focusable={focusable}
    />
  );
}

function ExactPreview({
  fileId,
  revision,
  filename,
  focusable,
}: {
  fileId: string;
  revision: string;
  filename: string;
  focusable: boolean;
}) {
  const stage = useRef<HTMLDivElement>(null);
  const base = usePreview({ id: fileId });
  const preview = useHistoricalPreview(base, {
    id: revision,
    filename,
  });
  return (
    <div className="artifact-preview">
      <PreviewStage
        preview={preview}
        {...(focusable && { stageRef: stage, stageTabIndex: 0 })}
        renaming={false}
        onReplace={undefined}
        onRestoreBackup={undefined}
        onChanged={undefined}
      />
    </div>
  );
}
