import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { useCopy } from "@/components/ui/use-copy";
import type { Attachment } from "@/lib/api/attachments";
import { PreviewFacts } from "./PreviewFacts";
import { PreviewState } from "./PreviewState";
import type { FileFamily } from "./file-words";
import {
  copyableLink,
  exportFile,
  openBlocked,
  storedBlocked,
} from "./preview-actions";
import type { Preview } from "./use-attachment-preview";

/** Takes the place of a rendered file when its bytes are here but it has no preview. */
export function UnsupportedPreview({
  preview,
  file,
  family,
  label,
  reason,
  renaming,
  onNavigate,
}: {
  preview: Preview;
  file: Attachment;
  family: FileFamily;
  label: string;
  reason: string;
  renaming: boolean;
  onNavigate?: (() => void) | undefined;
}) {
  const canOpen = !renaming && !preview.busy && openBlocked(preview) === null;
  const exportAvailable = !preview.external && storedBlocked(preview) === null;
  const link = copyableLink(preview);
  const { copied, error, copy } = useCopy();
  let nextAction = "";
  if (exportAvailable && !preview.busy)
    nextAction = canOpen
      ? " Open it in its app or export a copy."
      : " Export it to open it in another app.";
  else if (canOpen) nextAction = " Open it in its app.";

  return (
    <section
      className="attachment-unsupported-card"
      aria-label="File information"
    >
      <PreviewState
        family={family}
        label={label}
        title={file.display_name}
        sentence={reason + nextAction}
        action={
          <>
            {exportAvailable && (
              <Button
                size="sm"
                busy={preview.busy}
                onClick={() => exportFile(preview, file)}
              >
                <DesktopIcon
                  name="Download"
                  size={14}
                  data-icon="inline-start"
                />
                Export…
              </Button>
            )}
            {link && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void copy("link", link)}
              >
                {copied ? (
                  <DesktopIcon
                    name="Check"
                    size={14}
                    data-icon="inline-start"
                  />
                ) : (
                  <DesktopIcon name="Link" size={14} data-icon="inline-start" />
                )}
                {copied ? "Copied" : error ? "Copy unavailable" : "Copy link"}
              </Button>
            )}
            <span className="sr-only" role="status">
              {copied ? "Copied" : error}
            </span>
          </>
        }
      />
      <PreviewFacts preview={preview} onNavigate={onNavigate} />
    </section>
  );
}
