import { useContext, useEffect, useRef } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  previewPlaces,
  showsPicture,
} from "@/features/attachments/preview-places";
import { PreviewStage } from "@/features/attachments/PreviewStage";
import { usePreview } from "@/features/attachments/use-attachment-preview";
import { useHistoricalPreview } from "@/features/attachments/use-historical-preview";
import type { ArtifactFile } from "@/lib/api/artifacts";
import { ArtifactPlayer } from "./ArtifactPlayer";
import { fileIcon } from "./artifact-words";
import { PreviewDiscussionContext } from "./preview-discussion";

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
  const unavailable = !fileId || !revision || file.missing !== null;
  const onFacts = useContext(PreviewDiscussionContext)?.onFacts;
  // Nothing of a missing File can hold a new place.
  useEffect(() => {
    if (unavailable)
      onFacts?.({ member: file.name, picture: false, places: null });
  }, [onFacts, unavailable, file.name]);
  if (!fileId || !revision || unavailable)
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
      member={file.name}
      focusable={focusable}
    />
  );
}

function ExactPreview({
  fileId,
  revision,
  filename,
  member,
  focusable,
}: {
  fileId: string;
  revision: string;
  filename: string;
  member: string;
  focusable: boolean;
}) {
  const stage = useRef<HTMLDivElement>(null);
  const base = usePreview({ id: fileId });
  const preview = useHistoricalPreview(base, {
    id: revision,
    filename,
  });
  const discussion = useContext(PreviewDiscussionContext);
  const picture = showsPicture(preview);
  const places = previewPlaces(preview);
  const onFacts = discussion?.onFacts;
  useEffect(() => {
    onFacts?.({ member, picture, places });
  }, [onFacts, member, picture, places]);
  return (
    <div className="artifact-preview">
      <PreviewStage
        preview={preview}
        {...(focusable && { stageRef: stage, stageTabIndex: 0 })}
        renaming={false}
        onReplace={undefined}
        onRestoreBackup={undefined}
        onChanged={undefined}
        pictureOverlay={discussion?.overlay}
        pdfPlacing={discussion?.pdf}
        htmlPlacing={discussion?.html}
        mediaPlacing={
          discussion?.media && {
            ...discussion.media,
            frame: (element, player, audio) => (
              <ArtifactPlayer
                media={player}
                audio={audio}
                onMark={(span) => discussion.markTime?.(span)}
              >
                {element}
              </ArtifactPlayer>
            ),
          }
        }
      />
    </div>
  );
}
