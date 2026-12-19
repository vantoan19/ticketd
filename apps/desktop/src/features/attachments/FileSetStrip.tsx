import { useLayoutEffect, useRef } from "react";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import { useAvailability } from "@/features/sync-review/availability";
import { AttachmentThumbnail } from "./AttachmentThumbnail";
import type { Browse } from "./AttachmentPreview";

export function FileSetStrip({
  files,
  onSelect,
  currentId,
}: Browse & { currentId: string }) {
  const current = useRef<HTMLButtonElement>(null);
  const availability = useAvailability(
    files
      .filter((file) => file.kind === "local_snapshot")
      .map((file) => file.id),
  );
  useLayoutEffect(() => {
    current.current?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [currentId]);
  return (
    <div className="attachment-set-strip" role="group" aria-label="File set">
      {files.map((file, index) => {
        const active = file.id === currentId;
        const stored = availability.of(file.id)?.state;
        return (
          <div key={file.id} className="attachment-set-file">
            <Tooltip content={file.display_name} side="top">
              <Button
                ref={active ? current : undefined}
                variant="ghost"
                size="card"
                aria-label={file.display_name}
                aria-current={active || undefined}
                onClick={() => onSelect(file, index)}
              >
                <AttachmentThumbnail
                  file={file}
                  size="strip"
                  available={
                    availability.knownFor(file.id) &&
                    (stored === undefined || stored === "downloaded")
                  }
                />
              </Button>
            </Tooltip>
          </div>
        );
      })}
    </div>
  );
}
