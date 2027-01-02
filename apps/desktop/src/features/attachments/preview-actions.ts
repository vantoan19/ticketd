import type { StatusLineMessage } from "@/components/ui/use-status-line";
import { attachments, type Attachment } from "@/lib/api/attachments";
import type { Preview } from "./use-attachment-preview";

export function previewFileLabel(file: Attachment, fallback: string) {
  return file.kind === "external_reference"
    ? `Google Drive · ${file.display_name || fallback}`
    : file.original_filename || file.display_name || fallback;
}

/** Why neither Open nor Export can work right now, or null when the bytes are here. */
export function storedBlocked(preview: Preview): string | null {
  if (preview.gone) return "Its stored copy was deleted.";
  if (preview.missing) return "It’s missing from this computer.";
  if (preview.stored?.state === "downloading") return "Downloading…";
  if (preview.signedOut) return "Sign in to download it.";
  if (preview.awaited) return "Download it first.";
  if (preview.availabilityOmitted)
    return "This Workspace did not list the file.";
  if (!preview.availabilityKnown)
    return (
      preview.availabilityFailure?.title ?? "Checking where the file is stored…"
    );
  if (!preview.workspace) return "Loading the preview…";
  if (!preview.external && preview.info?.status === "unavailable")
    return "ticketd can’t read the stored copy.";
  return null;
}

/** Why Open can't work right now, or null when it can. */
export function openBlocked(preview: Preview): string | null {
  return (
    storedBlocked(preview) ??
    (preview.info?.can_open === false
      ? "No app on this computer opens it."
      : null)
  );
}

export function exportFile(preview: Preview, file: Attachment) {
  void preview.action("export the file", () => attachments.export(file));
}

export function copyableLink(preview: Preview) {
  return preview.gone || preview.file?.quarantined ? "" : preview.link;
}

export async function restoreQuarantinedFile(
  file: Attachment,
  changed: () => void,
): Promise<StatusLineMessage> {
  await attachments.restore(file.id, crypto.randomUUID());
  changed();
  return {
    message: `Restored ${file.display_name}`,
    undo: async () => {
      await attachments.quarantine(file.id, crypto.randomUUID());
      changed();
    },
  };
}
