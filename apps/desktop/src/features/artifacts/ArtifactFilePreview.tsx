import { use, useContext, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DockedViewBar } from "@/features/attachments/docked-view-bar";
import {
  previewPlaces,
  showsPicture,
} from "@/features/attachments/preview-places";
import { PreviewStage } from "@/features/attachments/PreviewStage";
import { usePreview } from "@/features/attachments/use-attachment-preview";
import { useHistoricalPreview } from "@/features/attachments/use-historical-preview";
import type { ArtifactFile } from "@/lib/api/artifacts";
import { MessageSquarePlus } from "@/lib/icons";
import { ArtifactPlayer } from "./ArtifactPlayer";
import { fileIcon } from "./artifact-words";
import { PreviewDiscussionContext } from "./preview-discussion";
import "./compare/compare.css";
import "./viewers.css";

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
  // A picture's view bar has a footer of its own; a comparison gives its own.
  const outer = use(DockedViewBar);
  const [footer, setFooter] = useState<HTMLDivElement | null>(null);
  const docked = !outer && picture;
  return (
    <DockedViewBar
      value={outer ?? (docked ? { host: footer, label: filename } : null)}
    >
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
          htmlInset={0}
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
        {docked && (
          <div className="artifact-view-foot">
            {discussion?.pin && <PinButton {...discussion.pin} />}
            <div ref={setFooter} />
          </div>
        )}
      </div>
    </DockedViewBar>
  );
}

function PinButton({
  picking,
  toggle,
}: {
  picking: boolean;
  toggle: () => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const was = useRef(false);
  // The picker goes away with the focus it had.
  useEffect(() => {
    if (was.current && !picking && document.activeElement === document.body)
      button.current?.focus();
    was.current = picking;
  }, [picking]);
  return (
    <span className="view-bar-docked">
      <Button
        ref={button}
        type="button"
        variant="ghost"
        size="control"
        aria-label="Pin on image"
        aria-pressed={picking}
        onClick={toggle}
      >
        <MessageSquarePlus />
        Pin
      </Button>
    </span>
  );
}
