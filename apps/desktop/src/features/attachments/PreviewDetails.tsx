import type { ComponentProps, ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { PreviewFacts } from "./PreviewFacts";
import { PreviewTags } from "./PreviewTags";

export function PreviewDetails({
  preview,
  onNavigate,
  heading,
  onClose,
}: Pick<ComponentProps<typeof PreviewFacts>, "preview" | "onNavigate"> & {
  heading?: ReactNode;
  onClose?: () => void;
}) {
  return (
    <aside className="attachment-preview-details" aria-label="Details">
      {heading ?? (
        <h3>
          Details
          {onClose && (
            <IconButton
              label="Close details"
              size="icon-compact"
              onClick={onClose}
            >
              <DesktopIcon name="X" />
            </IconButton>
          )}
        </h3>
      )}
      <PreviewFacts
        preview={preview}
        onNavigate={onNavigate}
        tags={
          preview.file && !preview.gone ? (
            <PreviewTags
              key={preview.file.id}
              id={preview.file.id}
              readOnly={!!preview.info?.merged_into}
            />
          ) : null
        }
      />
    </aside>
  );
}
