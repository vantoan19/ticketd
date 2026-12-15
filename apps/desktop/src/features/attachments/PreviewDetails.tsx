import type { ComponentProps, ReactNode } from "react";
import { PreviewFacts } from "./PreviewFacts";
import { PreviewTags } from "./PreviewTags";

export function PreviewDetails({
  preview,
  onNavigate,
  heading,
}: Pick<ComponentProps<typeof PreviewFacts>, "preview" | "onNavigate"> & {
  heading?: ReactNode;
}) {
  return (
    <aside className="attachment-preview-details" aria-label="Details">
      {heading ?? <h3>Details</h3>}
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
