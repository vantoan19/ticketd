import type { Attachment } from "@/lib/api/attachments";
import type { Availability } from "@/lib/sync-review-api";
import type { AttachmentActions } from "./AttachmentActionRows";
import { purged } from "./file-words";

/**
 * The Files library's actions on one file beyond Open and Rename…: what the
 * file's state allows. In the preview's "…" only the destructive ones apply,
 * since the preview has its own Export, Copy link, Download and Restore.
 */
export function libraryFileActions(
  file: Attachment,
  inPreview: boolean,
  on: {
    state: Availability["state"] | undefined;
    download: () => void;
    restore: () => void;
    copyLink: () => void;
    exportFile: () => void;
    remove: () => void;
    purge: () => void;
  },
): Omit<AttachmentActions, "onOpen" | "rename"> {
  const quarantined =
    Boolean(file.quarantined) && file.purge_state !== "purged";
  return {
    ...(!inPreview &&
      on.state === "not_downloaded" && { download: () => on.download() }),
    ...(!inPreview &&
      quarantined &&
      !purged(file) && { restore: () => on.restore() }),
    ...(!inPreview &&
      !file.quarantined && {
        copyLink: () => on.copyLink(),
        ...(file.kind === "local_snapshot" && {
          exportFile: {
            run: () => on.exportFile(),
            reason:
              on.state === "not_downloaded"
                ? "Download it first."
                : on.state === "downloading"
                  ? "Downloading…"
                  : null,
          },
        }),
      }),
    ...(file.kind === "external_reference" && {
      removeRemote: () => on.remove(),
    }),
    ...(quarantined && {
      purge: {
        run: () => on.purge(),
        pending: file.purge_state === "pending",
      },
    }),
  };
}
