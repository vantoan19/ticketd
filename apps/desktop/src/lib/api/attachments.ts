import { convertFileSrc } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { invoke } from "@/lib/api/bridge-failure";
import { recordOriginSchema } from "@/lib/api/provenance";
import { g, type Infer } from "@/lib/wire-guard";
import type {
  Attachment,
  AttachmentBrowseCounts,
  AttachmentBrowseRow,
  AttachmentBrowseSort,
  AttachmentBrowseType,
  AttachmentCleanupReview,
  AttachmentContactSheetSource,
  AttachmentCurrentStack,
  AttachmentCurrentWork,
  AttachmentFamily,
  AttachmentFilesSearch,
  AttachmentHome,
  AttachmentMerge,
  AttachmentProtectionSummary,
  AttachmentRevision,
  AttachmentSearchResult,
  AttachmentState,
  AttachmentUploadDestination,
  AttachmentUsage,
  CaptureSource,
  DriveAccess,
  DriveConfiguration,
  DriveCopyInspection,
  DriveReference,
  DriveUploadDestination,
  DuplicateAttachmentGroup,
  HtmlPreviewArchiveFallback,
  HtmlPreviewSession,
  PreviewInfo,
  UploadProgress,
  attachmentsLazy,
} from "./attachments-lazy";

export type {
  Attachment,
  AttachmentBrowseCounts,
  AttachmentBrowseRow,
  AttachmentBrowseSort,
  AttachmentBrowseType,
  AttachmentCleanupReview,
  AttachmentContactSheetSource,
  AttachmentCurrentStack,
  AttachmentCurrentWork,
  AttachmentFamily,
  AttachmentFilesSearch,
  AttachmentHome,
  AttachmentMerge,
  AttachmentProtectionSummary,
  AttachmentRevision,
  AttachmentSearchResult,
  AttachmentState,
  AttachmentUploadDestination,
  AttachmentUsage,
  CaptureSource,
  DriveAccess,
  DriveConfiguration,
  DriveCopyInspection,
  DriveReference,
  DriveUploadDestination,
  DuplicateAttachmentGroup,
  HtmlPreviewArchiveFallback,
  HtmlPreviewSession,
  PreviewInfo,
  UploadProgress,
};

export const attachmentSchema = g.object({
  id: g.string(),
  display_name: g.string(),
  original_filename: g.string(),
  size_bytes: g.number().nonnegative().nullable(),
  kind: g.enum(["local_snapshot", "external_reference"]),
  uploaded_copy: g.boolean().optional(),
  locator: g.string(),
  quarantined: g.boolean().optional(),
  purge_state: g.enum(["retained", "pending", "purged"]).optional(),
  added_at: g.string().nullable().optional(),
  origin: recordOriginSchema.nullish(),
  link_origin: recordOriginSchema.nullish(),
});

const attachmentRevisionGuard = g.object({
  id: g.string(),
  filename: g.string(),
  size_bytes: g.number().nonnegative(),
  first_saved_at: g.string().nullable(),
  saved_at: g.string().nullable(),
  replaced_at: g.string().nullish(),
  expired_at: g.string().nullish(),
  author: g.string().nullable(),
  label: g.string().nullable(),
  current: g.boolean(),
  merged_source: g
    .object({
      id: g.string(),
      uploaded_at: g.string().nullable(),
      tags: g.array(g.string()),
    })
    .optional(),
});

const resolvedAttachmentSchema = attachmentSchema.extend({
  kept_version: attachmentRevisionGuard.optional(),
});

const draftRetentionSchema = g.object({
  owner: g.string(),
  kind: g.enum(["draft", "undo"]),
  revision: g.number().int().nonnegative(),
  payload: g.unknown().nullable(),
  markdown: g.array(g.string()),
});
export type DraftRetention = Infer<typeof draftRetentionSchema>;

export const draftRetention = {
  async cutoverPending() {
    return g.boolean().parse(await invoke("draft_cutover_pending"));
  },
  async completeCutover() {
    await invoke("complete_draft_cutover");
  },
  async list() {
    return g
      .array(draftRetentionSchema)
      .parse(await invoke("draft_retentions"));
  },
  async retain(draft: DraftRetention) {
    return draftRetentionSchema.parse(await invoke("retain_draft", { draft }));
  },
};

type AttachmentsApi = typeof attachmentsLazy;

type AsyncAttachmentMethodKey = {
  [K in keyof AttachmentsApi]: AttachmentsApi[K] extends (
    ...args: never[]
  ) => Promise<unknown>
    ? K
    : never;
}[keyof AttachmentsApi];

let loadingLazy: Promise<typeof import("./attachments-lazy")> | null = null;
function loadLazy() {
  return (loadingLazy ??= import("./attachments-lazy").catch((err: unknown) => {
    loadingLazy = null;
    throw err;
  }));
}

const LAZY_METHODS = [
  "tags",
  "setOrdinaryTag",
  "setTagGroupValue",
  "removeRemote",
  "uploadDestination",
  "setUploadDestination",
  "useSyncUploadsFolder",
  "beginUpload",
  "inspectDriveCopy",
  "cleanupReview",
  "checkDriveReference",
  "recoverDriveReference",
  "cleanupReviews",
  "chooseDriveFolder",
  "checkDriveUpload",
  "preview",
  "merge",
  "duplicateGroups",
  "mergeDuplicateGroup",
  "history",
  "updateContent",
  "keepVersion",
  "restoreVersion",
  "openHtmlPreview",
  "pdf",
  "text",
  "textFirstLine",
  "driveInfo",
  "driveConfiguration",
  "selectDrive",
  "search",
  "searchFiles",
  "currentWork",
  "browse",
  "stackPage",
  "browseCounts",
  "missing",
  "homeSet",
  "contactSheet",
  "finished",
  "unused",
  "usage",
  "uploadLimit",
  "setUploadLimit",
  "uri",
  "forTicket",
  "recent",
  "upload",
] as const satisfies readonly AsyncAttachmentMethodKey[];

type LazyAttachmentMethodKey = (typeof LAZY_METHODS)[number];
type EagerAttachmentMethodKey = Exclude<
  keyof AttachmentsApi,
  LazyAttachmentMethodKey
>;

function buildLazyForwarders(): Pick<AttachmentsApi, LazyAttachmentMethodKey> {
  const forwarders = {} as Pick<AttachmentsApi, LazyAttachmentMethodKey>;
  for (const method of LAZY_METHODS) {
    forwarders[method] = (async (...args: unknown[]) => {
      const { attachmentsLazy } = await loadLazy();
      const fn = attachmentsLazy[method] as (...callArgs: unknown[]) => unknown;
      return fn(...args);
    }) as never;
  }
  return forwarders;
}

const eagerAttachments: Pick<AttachmentsApi, EagerAttachmentMethodKey> = {
  async workspaceId() {
    return g
      .string()
      .min(1)
      .parse(await invoke("attachment_workspace_id"));
  },
  mediaUrl(workspace: string, id: string, locator?: string) {
    const directory = locator?.split("/", 1)[0];
    const payload = directory?.startsWith("revision-")
      ? directory.match(/[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i)?.[0]
      : undefined;
    const url = `${convertFileSrc(workspace, "attachment-media")}/${encodeURIComponent(id)}`;
    // WebView2 can reuse decoded media for a URL even with a no-store response.
    return payload ? `${url}?payload=${payload}` : url;
  },
  async openRemovedRemote(url: string) {
    await invoke("open_removed_drive_file", { url });
  },
  async purge(id: string) {
    return attachmentSchema.parse(await invoke("purge_attachment", { id }));
  },
  async quarantine(id: string, requestId: string) {
    return attachmentSchema.parse(
      await invoke("quarantine_attachment", { id, requestId }),
    );
  },
  async restore(id: string, requestId: string) {
    return attachmentSchema.parse(
      await invoke("restore_attachment", { id, requestId }),
    );
  },
  async openDriveUpload(requestId: string) {
    await invoke("open_drive_upload", { requestId });
  },
  async undoMerge(merge: AttachmentMerge) {
    await invoke("undo_attachment_merge", { merge });
  },
  async versionUri(id: string, revision: string) {
    return g
      .string()
      .parse(await invoke("attachment_version_uri", { id, revision }));
  },
  async undoContent(token: string) {
    return attachmentSchema.parse(
      await invoke("undo_attachment_content", { token }),
    );
  },
  async downloadRevision(id: string, revision: string) {
    await invoke("download_attachment_revision", { id, revision });
  },
  async html(workspace: string, id: string) {
    return g.string().parse(await invoke("attachment_html", { workspace, id }));
  },
  async renewHtmlPreview(token: string) {
    return g.boolean().parse(await invoke("renew_html_preview", { token }));
  },
  async closeHtmlPreview(token: string) {
    await invoke("close_html_preview", { token });
  },
  async openHtmlPreviewLink(token: string, url: string) {
    await invoke("open_html_preview_link", { token, url });
  },
  async cancelDriveSelection(operationId: string) {
    await invoke("cancel_drive_selection", { operationId });
  },
  async recordPdfPages(workspace: string, id: string, pages: number) {
    await invoke("record_attachment_pdf_pages", { workspace, id, pages });
  },
  async recordOpen(workspace: string, id: string) {
    return g
      .string()
      .parse(await invoke("record_attachment_open", { workspace, id }));
  },
  async rename(id: string, displayName: string, requestId: string) {
    return attachmentSchema.parse(
      await invoke("rename_attachment", { id, displayName, requestId }),
    );
  },
  async resolve(uri: string) {
    return resolvedAttachmentSchema.parse(
      await invoke("resolve_attachment_uri", { uri }),
    );
  },
  async inspect(id: string) {
    return attachmentSchema.parse(await invoke("inspect_attachment", { id }));
  },
  async chooseFile(multiple = true) {
    const chosen = await open({
      title: "Attach file",
      directory: false,
      multiple,
    });
    return typeof chosen === "string" ? [chosen] : (chosen ?? []);
  },
  async cancel(requestId: string) {
    await invoke("cancel_attachment_upload", { requestId });
  },
  async setTicket(
    reference: string,
    attachmentId: string,
    present: boolean,
    requestId: string,
  ) {
    await invoke("set_ticket_attachment", {
      reference,
      attachmentId,
      present,
      requestId,
    });
  },
  async open(id: string) {
    await invoke("open_attachment", { id });
  },
  async replaceTicket(
    reference: string,
    previousId: string,
    replacementId: string,
    requestId: string,
  ) {
    await invoke("replace_ticket_attachment", {
      reference,
      previousId,
      replacementId,
      requestId,
    });
  },
  async export(file: Attachment) {
    const destination = await save({
      title: "Export file",
      defaultPath: file.original_filename,
    });
    if (destination)
      await invoke("export_attachment", { id: file.id, destination });
  },
};

export const attachments: AttachmentsApi = {
  ...buildLazyForwarders(),
  ...eagerAttachments,
};
