import { convertFileSrc } from "@tauri-apps/api/core";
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
  "openRemovedRemote",
  "uploadDestination",
  "setUploadDestination",
  "useSyncUploadsFolder",
  "beginUpload",
  "inspectDriveCopy",
  "cleanupReview",
  "purge",
  "checkDriveReference",
  "recoverDriveReference",
  "cleanupReviews",
  "quarantine",
  "restore",
  "openDriveUpload",
  "chooseDriveFolder",
  "checkDriveUpload",
  "preview",
  "merge",
  "duplicateGroups",
  "mergeDuplicateGroup",
  "undoMerge",
  "history",
  "updateContent",
  "keepVersion",
  "restoreVersion",
  "versionUri",
  "undoContent",
  "downloadRevision",
  "html",
  "openHtmlPreview",
  "closeHtmlPreview",
  "openHtmlPreviewLink",
  "pdf",
  "text",
  "textFirstLine",
  "driveInfo",
  "driveConfiguration",
  "selectDrive",
  "cancelDriveSelection",
  "search",
  "searchFiles",
  "recordPdfPages",
  "recordOpen",
  "currentWork",
  "browse",
  "stackPage",
  "browseCounts",
  "missing",
  "homeSet",
  "contactSheet",
  "finished",
  "unused",
  "rename",
  "usage",
  "uploadLimit",
  "setUploadLimit",
  "uri",
  "resolve",
  "forTicket",
  "recent",
  "inspect",
  "chooseFile",
  "upload",
  "cancel",
  "setTicket",
  "open",
  "replaceTicket",
  "export",
] as const;

const lazyForwarders: Record<string, (...args: unknown[]) => Promise<unknown>> =
  {};
for (const method of LAZY_METHODS) {
  lazyForwarders[method] = async (...args: unknown[]) => {
    const { attachmentsLazy } = await loadLazy();
    const fn = attachmentsLazy[method] as (...callArgs: unknown[]) => unknown;
    return fn(...args);
  };
}

export const attachments: AttachmentsApi = Object.assign(lazyForwarders, {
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
}) as unknown as AttachmentsApi;
