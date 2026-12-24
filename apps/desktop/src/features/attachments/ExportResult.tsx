import type { RefObject } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import "./file-dialog.css";
import type { MarkdownExport } from "@/lib/api/portable-export";
import type { FailureDescription } from "@/lib/api/describe-failure";

/** What an export wrote, with Show Markdown and Show manifest. */
export function ExportResult({
  result,
  error,
  reveal,
  onClose,
  returnFocus,
}: {
  result: MarkdownExport;
  error: FailureDescription | null;
  reveal: (path: string) => void;
  onClose: () => void;
  returnFocus?: RefObject<HTMLElement | null>;
}) {
  const omitted = result.attachments.filter((file) => file.omission).length;
  return (
    <DialogShell
      open
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      {...(returnFocus && { returnFocus })}
      title={
        result.status === "partial"
          ? "Export partially complete"
          : "Export complete"
      }
      description={
        <span data-file-dialog="export">
          Markdown links to local copies and keeps Google Drive links. Each
          local file appears once.
        </span>
      }
      primaryLabel="Show Markdown"
      cancelLabel="Done"
      showClose={false}
      blockedReason={null}
      error={error && <FailureAlert size="compact" failure={error} />}
      footerLeading={
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={() => reveal(result.manifest_path)}
        >
          Show manifest
        </Button>
      }
      onSubmit={() => reveal(result.markdown_path)}
    >
      {result.status === "partial" && (
        <p role="status" className="portable-export-warning">
          <DesktopIcon name="TriangleAlert" size={16} />
          {omitted === 1 ? "One file was" : `${omitted} files were`} omitted.
          Review the manifest before sharing.
        </p>
      )}
      <dl className="portable-export-summary" aria-label="Export summary">
        {(
          [
            [
              "Local files",
              new Set(
                result.attachments.flatMap((file) =>
                  file.path ? [file.path] : [],
                ),
              ).size,
            ],
            [
              "External links",
              new Set(
                result.attachments.flatMap((file) =>
                  file.external_url ? [file.external_url] : [],
                ),
              ).size,
            ],
            ["Omissions", omitted],
          ] as const
        ).map(([label, count]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{count}</dd>
          </div>
        ))}
      </dl>
      {result.attachments.some((file) => file.external_url) && (
        <p className="portable-export-note">
          Recipients need Google Drive access to open the linked files.
        </p>
      )}
      <p className="portable-export-location">{result.directory}</p>
      <ul
        className="portable-export-files"
        aria-label="Exported files and omissions"
      >
        {result.attachments.map((file) => (
          <li key={file.uri} data-omitted={file.omission ? "" : undefined}>
            {file.omission ? (
              <DesktopIcon name="TriangleAlert" size={16} />
            ) : file.path ? (
              <DesktopIcon name="Check" size={16} />
            ) : (
              <DesktopIcon name="ExternalLink" size={16} />
            )}
            <div>
              <strong>{file.display_name}</strong>
              <p>
                {file.omission ??
                  (file.path
                    ? `${file.kind === "uploaded_copy" ? "Verified uploaded copy" : "Copied"} · ${file.path}`
                    : "Linked to the current version in Google Drive")}
              </p>
              {file.external_url && (
                <p className="break-all">{file.external_url}</p>
              )}
            </div>
          </li>
        ))}
      </ul>
      {result.status === "partial" && (
        <p role="status" className="portable-export-note">
          Omitted files keep their references in Markdown.
        </p>
      )}
    </DialogShell>
  );
}
