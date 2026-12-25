import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PreviewStage } from "@/features/attachments/PreviewStage";
import { usePreview } from "@/features/attachments/use-attachment-preview";
import { useHistoricalPreview } from "@/features/attachments/use-historical-preview";
import type { ArtifactFile } from "@/lib/api/artifacts";
import { fileIcon } from "./artifact-words";

/** One exact File of a version, in the Files preview stages. */
export function ArtifactFilePreview({ file }: { file: ArtifactFile }) {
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
    />
  );
}

function ExactPreview({
  fileId,
  revision,
  filename,
}: {
  fileId: string;
  revision: string;
  filename: string;
}) {
  const base = usePreview({ id: fileId });
  const preview = useHistoricalPreview(base, {
    id: revision,
    filename,
  });
  return (
    <div className="artifact-preview">
      <PreviewStage
        preview={preview}
        renaming={false}
        onReplace={undefined}
        onRestoreBackup={undefined}
        onChanged={undefined}
      />
    </div>
  );
}
