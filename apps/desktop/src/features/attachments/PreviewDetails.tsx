import type { ComponentProps } from "react";
import { PreviewFacts } from "./PreviewFacts";
import { PreviewTags } from "./PreviewTags";

export function PreviewDetails({
  preview,
  onNavigate,
}: Pick<ComponentProps<typeof PreviewFacts>, "preview" | "onNavigate">) {
  return (
    <aside className="attachment-preview-details" aria-label="Details">
      <h3>Details</h3>
      <PreviewFacts
        preview={preview}
        onNavigate={onNavigate}
        tags={
          preview.file && !preview.gone ? (
            <PreviewTags key={preview.file.id} id={preview.file.id} />
          ) : null
        }
      />
    </aside>
  );
}
