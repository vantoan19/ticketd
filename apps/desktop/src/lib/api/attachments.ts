import { projectStatusRefSchema } from "@/lib/api/project-status-ref";
import { recordOriginSchema } from "@/lib/api/provenance";
import type { LibraryTagFilter } from "@/lib/api/library-tag-filter";
import { Channel, convertFileSrc } from "@tauri-apps/api/core";
import { invoke } from "@/lib/api/bridge-failure";
import { open, save } from "@tauri-apps/plugin-dialog";
import { lazySchema } from "@/lib/api/lazy-schema";
import { ticketStatuses } from "@/lib/statuses";
import { z } from "zod";
import type { CurrentWorkWithCounts as WireAttachmentCurrentWork } from "./bindings/CurrentWorkWithCounts";
import type { AttachmentPageWithCounts as WireAttachmentPage } from "./bindings/AttachmentPageWithCounts";
import type { AttachmentProtectionSummary as WireAttachmentProtectionSummary } from "./bindings/AttachmentProtectionSummary";
import type { AttachmentSearchRow as WireAttachmentSearchResult } from "./bindings/AttachmentSearchRow";
import type { ValidatedWire } from "./validated-wire";

export const htmlPreviewSessionSchema = lazySchema(() =>
  z
    .object({
      url: z.url(),
      origin: z.string().regex(/^http:\/\/127\.0\.0\.1:\d+$/),
      token: z.string().regex(/^[0-9a-f]{64}$/),
      nonce: z.string().regex(/^[0-9a-f]{64}$/),
      linkNonce: z.string().regex(/^[0-9a-f]{64}$/),
      pages: z.array(z.string()),
    })
    .refine(({ url, origin, token }) => {
      const prefix = `/p/${token}/`;
      if (!url.startsWith(origin + prefix)) return false;
      try {
        const { pathname } = new URL(url);
        return (
          pathname.startsWith(prefix) &&
          decodeURIComponent(pathname.slice(prefix.length)).length > 0
        );
      } catch {
        return false;
      }
    }, "Invalid HTML preview session URL"),
);
export type HtmlPreviewSession = z.infer<typeof htmlPreviewSessionSchema>;

const htmlPreviewArchiveFallbackSchema = lazySchema(() =>
  z.object({
    archive_status: z.enum(["unsupported", "invalid_archive", "too_large"]),
    message: z.string().nullable(),
  }),
);
export type HtmlPreviewArchiveFallback = z.infer<
  typeof htmlPreviewArchiveFallbackSchema
>;
const openHtmlPreviewSchema = lazySchema(() =>
  z.union([htmlPreviewSessionSchema, htmlPreviewArchiveFallbackSchema]),
);

export const attachmentSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    display_name: z.string(),
    original_filename: z.string(),
    size_bytes: z.number().nonnegative().nullable(),
    kind: z.enum(["local_snapshot", "external_reference"]),
    uploaded_copy: z.boolean().optional(),
    locator: z.string(),
    quarantined: z.boolean().optional(),
    purge_state: z.enum(["retained", "pending", "purged"]).optional(),
    added_at: z.string().nullable().optional(),
    origin: recordOriginSchema.nullish(),
    link_origin: recordOriginSchema.nullish(),
  }),
);
export type Attachment = z.infer<typeof attachmentSchema>;
const attachmentRevisionSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    filename: z.string(),
    size_bytes: z.number().nonnegative(),
    first_saved_at: z.string().nullable(),
    saved_at: z.string().nullable(),
    replaced_at: z.string().nullish(),
    expired_at: z.string().nullish(),
    author: z.string().nullable(),
    label: z.string().nullable(),
    current: z.boolean(),
    merged_source: z
      .object({
        id: z.string(),
        uploaded_at: z.string().nullable(),
        tags: z.array(z.string()),
      })
      .optional(),
  }),
);
export type AttachmentRevision = z.infer<typeof attachmentRevisionSchema>;
const attachmentMergeSchema = lazySchema(() =>
  z.object({
    source_id: z.string(),
    target_id: z.string(),
    revision_id: z.string(),
    workspace_generation: z.string(),
  }),
);
export type AttachmentMerge = z.infer<typeof attachmentMergeSchema>;
const duplicateAttachmentGroupSchema = lazySchema(() =>
  z.object({
    key: z.string(),
    snapshot: z.string(),
    filename: z.string(),
    ticket_count: z.number().int().nonnegative(),
    plan_count: z.number().int().nonnegative(),
    files: z
      .array(
        z.object({
          attachment: attachmentSchema,
          owner_label: z.string(),
          available: z.boolean(),
        }),
      )
      .min(2),
  }),
);
export type DuplicateAttachmentGroup = z.infer<
  typeof duplicateAttachmentGroupSchema
>;
const contentChangeSchema = lazySchema(() =>
  z.object({
    attachment: attachmentSchema,
    changed: z.boolean(),
    undo_token: z.string().nullish(),
  }),
);
export const attachmentHomePlanSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string(), archived: z.boolean() }),
);
export const attachmentHomeSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({
      kind: z.literal("ticket"),
      id: z.string(),
      reference: z.string(),
      title: z.string(),
      status: z.enum(ticketStatuses),
      project_status: projectStatusRefSchema.optional(),
      plan: attachmentHomePlanSchema.nullable(),
    }),
    z.object({
      kind: z.literal("document"),
      id: z.string(),
      title: z.string(),
      plan: attachmentHomePlanSchema.nullable(),
      spec: z.boolean(),
    }),
  ]),
);
export type AttachmentHome = z.infer<typeof attachmentHomeSchema>;
export type AttachmentContactSheetSource = {
  kind: AttachmentHome["kind"] | "plan";
  id: string;
};
const attachmentProtectionSummarySchema = lazySchema(() =>
  z.object({
    eligible: z.boolean(),
    legacy_drafts_pending: z.boolean(),
    protections: z.array(
      z.object({
        kind: z.string(),
        owner: z.string(),
        ticket_id: z.string().nullable(),
        trashed: z.boolean(),
      }),
    ),
  }),
);
export type AttachmentProtectionSummary = ValidatedWire<
  typeof attachmentProtectionSummarySchema,
  WireAttachmentProtectionSummary
>;
export const attachmentUsageSchema = lazySchema(() =>
  attachmentProtectionSummarySchema.extend({
    retained_revision_bytes: z.number().nonnegative().optional(),
  }),
);
export type AttachmentUsage = z.infer<typeof attachmentUsageSchema>;
export type AttachmentState = "all" | "in_use" | "unused" | "quarantined";
const cleanupReviewSchema = lazySchema(() =>
  z.object({
    attachment: attachmentSchema,
    eligible: z.boolean(),
    purge_eligible: z.boolean().optional(),
    remove_eligible: z.boolean().optional(),
    reason: z.string(),
    usage: attachmentUsageSchema,
  }),
);
export type AttachmentCleanupReview = z.infer<typeof cleanupReviewSchema>;
const attachmentSearchResultSchema = lazySchema(() =>
  z
    .object({
      attachment: attachmentSchema,
      tags: z.array(z.string()).optional(),
      usage: attachmentProtectionSummarySchema,
      related: z.boolean(),
      /** A kept local file whose stored copy is no longer on this computer. */
      missing: z.boolean().optional(),
      owner_label: z.string().optional(),
      last_opened_at: z.string().nullable().default(null),
    })
    .transform((row) => ({ ...row, opened: row.last_opened_at !== null })),
);
export type AttachmentSearchResult = ValidatedWire<
  typeof attachmentSearchResultSchema,
  WireAttachmentSearchResult
>;
const attachmentFamilySchema = lazySchema(() =>
  z.enum([
    "image",
    "audio",
    "video",
    "text",
    "code",
    "table",
    "pdf",
    "archive",
    "file",
  ]),
);
export type AttachmentFamily = z.infer<typeof attachmentFamilySchema>;
const attachmentBrowseRowSchema = lazySchema(() =>
  z.object({
    attachment: attachmentSchema,
    tags: z.array(z.string()).optional(),
    family: attachmentFamilySchema,
    pdf_pages: z.number().int().positive().nullable(),
    home: attachmentHomeSchema.nullable(),
    used_in: z.number().int().nonnegative(),
    opened: z.boolean(),
    last_opened_at: z.string().nullable(),
    legacy_drafts_pending: z.boolean(),
  }),
);
export type AttachmentBrowseRow = z.infer<typeof attachmentBrowseRowSchema>;
export type AttachmentBrowseSort = "added" | "opened" | "name" | "largest";
export type AttachmentBrowseType =
  "all" | "pictures" | "pdfs" | "reports" | "text" | "archives" | "video";
const attachmentBrowseCountsSchema = lazySchema(() =>
  z.object({
    all: z.number().int().nonnegative(),
    pictures: z.number().int().nonnegative(),
    pdfs: z.number().int().nonnegative(),
    reports: z.number().int().nonnegative(),
    text: z.number().int().nonnegative(),
    archives: z.number().int().nonnegative(),
    video: z.number().int().nonnegative(),
    quarantined: z.number().int().nonnegative(),
  }),
);
export type AttachmentBrowseCounts = z.infer<
  typeof attachmentBrowseCountsSchema
>;
const attachmentCountsReadSchema = lazySchema(() =>
  z.union([
    z.object({ Ok: attachmentBrowseCountsSchema }),
    z.object({ Err: z.unknown() }),
  ]),
);
const attachmentBrowsePageSchema = lazySchema(() =>
  z.object({
    rows: z.array(attachmentBrowseRowSchema),
    next_offset: z.number().int().nonnegative().nullable(),
    counts: attachmentCountsReadSchema.optional(),
  }),
);

type AttachmentBrowsePage = ValidatedWire<
  typeof attachmentBrowsePageSchema,
  WireAttachmentPage
>;

const attachmentFilesSearchSchema = lazySchema(() =>
  z.object({
    names: z.array(attachmentBrowseRowSchema),
    homes: z.array(
      z.object({
        source: z.union([
          attachmentHomeSchema,
          z.object({
            kind: z.literal("plan"),
            id: z.string(),
            title: z.string(),
          }),
        ]),
        files: z.array(attachmentBrowseRowSchema),
      }),
    ),
    names_count: z.number().int().nonnegative(),
    work_count: z.number().int().nonnegative(),
  }),
);
export type AttachmentFilesSearch = z.infer<typeof attachmentFilesSearchSchema>;
const attachmentCurrentStackSchema = lazySchema(() =>
  z.object({
    source: attachmentHomeSchema,
    members: z.array(
      z.object({
        id: z.string(),
        unread: z.boolean(),
        local: z.boolean(),
      }),
    ),
    newest: z.string().nullable(),
    has_tags: z.boolean(),
  }),
);
export type AttachmentCurrentStack = z.infer<
  typeof attachmentCurrentStackSchema
>;

const attachmentCurrentWorkSchema = lazySchema(() =>
  z.object({
    groups: z.array(
      z.object({
        plan: attachmentHomePlanSchema.nullable(),
        files: z.array(attachmentBrowseRowSchema),
        stacks: z.array(attachmentCurrentStackSchema).default([]),
        folded_count: z.number().int().positive().optional(),
      }),
    ),
    current: z.number().int().nonnegative(),
    finished: z.number().int().nonnegative(),
    unused: z.number().int().nonnegative(),
    unused_size_bytes: z.number().int().nonnegative(),
    counts: attachmentCountsReadSchema.optional(),
  }),
);
export type AttachmentCurrentWork = ValidatedWire<
  typeof attachmentCurrentWorkSchema,
  WireAttachmentCurrentWork
>;

const previewSchema = lazySchema(() =>
  z.object({
    attachment: attachmentSchema,
    uploaded_copy: z.boolean().optional(),
    status: z.enum([
      "available",
      "unsupported",
      "missing",
      "incomplete",
      "unavailable",
      "too_large",
      "invalid_html",
      "invalid_archive",
    ]),
    merged_into: z.string().optional(),
    media_type: z
      .enum([
        "image/png",
        "image/jpeg",
        "image/gif",
        "image/webp",
        "image/bmp",
        "audio/mpeg",
        "audio/wav",
        "audio/ogg",
        "audio/mp4",
        "video/mp4",
        "video/webm",
        "video/ogg",
      ])
      .nullable(),
    /** A picture's size from its header, known before its bytes arrive. */
    picture: z
      .object({
        width: z.number().int().positive(),
        height: z.number().int().positive(),
      })
      .optional(),
    message: z.string().nullable(),
    can_open: z.boolean(),
    home: attachmentHomeSchema.nullish(),
    /** The start of a plain-text file, shown in place of a media preview. */
    text_excerpt: z
      .object({ text: z.string(), truncated: z.boolean() })
      .nullable()
      .optional(),
    /** A UTF-8 report eligible for the interactive HTML viewer. */
    html: z.boolean().optional(),
    html_bundle_pending: z.boolean().optional(),
    html_bundle: z
      .object({
        default_entry: z.string().min(1),
        pages: z.array(z.string().min(1)).min(1),
      })
      .refine(({ default_entry, pages }) => pages.includes(default_entry))
      .nullish(),
    /** A stored PDF the viewer renders page by page; its bytes come from `pdf()`. */
    pdf: z.boolean().optional(),
    /** A plain-text file the viewer reads with `text()`: whole, or only its end when long. */
    text: z
      .object({
        total_bytes: z.number().int().nonnegative(),
        shown_bytes: z.number().int().nonnegative(),
        partial: z.boolean(),
      })
      .nullable()
      .optional(),
    usage: z.object({
      total: z.number().int().nonnegative(),
      legacy_drafts_pending: z.boolean(),
      entries: z.array(
        z.object({
          kind: z.string(),
          owner: z.string(),
          label: z.string(),
          trashed: z.boolean(),
          target: z
            .object({ kind: z.enum(["ticket", "document"]), id: z.string() })
            .nullable()
            .optional(),
        }),
      ),
    }),
  }),
);
export type PreviewInfo = z.infer<typeof previewSchema>;
const progressSchema = lazySchema(() =>
  z.object({
    copied: z.number().nonnegative(),
    total: z.number().nonnegative(),
  }),
);
export type UploadProgress = z.infer<typeof progressSchema>;
export type CaptureSource = string | File;

const draftRetentionSchema = lazySchema(() =>
  z.object({
    owner: z.string(),
    kind: z.enum(["draft", "undo"]),
    revision: z.number().int().nonnegative(),
    payload: z.unknown().nullable(),
    markdown: z.array(z.string()),
  }),
);
export type DraftRetention = z.infer<typeof draftRetentionSchema>;

export const draftRetention = {
  async cutoverPending() {
    return z.boolean().parse(await invoke("draft_cutover_pending"));
  },
  async completeCutover() {
    await invoke("complete_draft_cutover");
  },
  async list() {
    return z
      .array(draftRetentionSchema)
      .parse(await invoke("draft_retentions"));
  },
  async retain(draft: DraftRetention) {
    return draftRetentionSchema.parse(await invoke("retain_draft", { draft }));
  },
};

const driveReferenceSchema = lazySchema(() =>
  z.object({
    connection_id: z.string(),
    metadata: z.object({
      id: z.string(),
      name: z.string(),
      mime_type: z.string(),
      size_bytes: z.number().nonnegative().nullable(),
      web_url: z.string(),
      resource_key: z.string().nullable(),
    }),
  }),
);
export type DriveReference = z.infer<typeof driveReferenceSchema>;
export const driveCopyStatusSchema = lazySchema(() =>
  z.enum(["unchanged", "changed", "unknown", "unsupported", "unavailable"]),
);
const driveCopyInspectionSchema = lazySchema(() =>
  z.object({
    status: driveCopyStatusSchema,
    message: z.string(),
    last_known: driveReferenceSchema.shape.metadata,
    current: z
      .object({
        metadata: driveReferenceSchema.shape.metadata,
        sha256_checksum: z.string().nullable(),
        version: z.string().nullable(),
        can_download: z.boolean().nullable(),
      })
      .nullable(),
    error_kind: z.string().nullable(),
  }),
);
export type DriveCopyInspection = z.infer<typeof driveCopyInspectionSchema>;
const driveAccessSchema = lazySchema(() =>
  z.object({
    reference: driveReferenceSchema,
    failure: z
      .object({
        kind: z.enum([
          "unconfigured",
          "reauthorize",
          "select_file",
          "permission_denied",
          "missing",
          "inaccessible_or_missing",
          "offline",
          "rate_limited",
          "unsupported",
          "invalid_response",
          "cancelled",
          "uncertain",
        ]),
        message: z.string(),
      })
      .nullable(),
  }),
);
export type DriveAccess = z.infer<typeof driveAccessSchema>;
export const driveDestinationSchema = lazySchema(() =>
  z.object({
    connection_id: z.string(),
    folder_id: z.string(),
    resource_key: z.string().nullable(),
  }),
);
export type DriveUploadDestination = z.infer<typeof driveDestinationSchema>;
export const attachmentUploadDestinationSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("local") }),
    z.object({
      kind: z.literal("google_drive"),
      destination: driveDestinationSchema,
      folder_name: z.string(),
      /** The Google account the folder was chosen with, when it is known. */
      account: z.string().nullish(),
      /** The Workspace folder whose Uploads folder this is, while it is one. */
      sync_folder: z.string().nullish(),
    }),
  ]),
);
export type AttachmentUploadDestination = z.infer<
  typeof attachmentUploadDestinationSchema
>;
const driveConfigurationSchema = lazySchema(() =>
  z.object({
    configured: z.boolean(),
    message: z.string(),
  }),
);
export type DriveConfiguration = z.infer<typeof driveConfigurationSchema>;

/**
 * A raw IPC response arrives as bytes or an ArrayBuffer (compared by tag, not by realm). When
 * Tauri's custom protocol fails it retries through postMessage, which delivers the same bytes
 * as a plain array of integers from 0 to 255; anything else in an array is not bytes.
 */
export function rawBytes(value: unknown, what: string): Uint8Array {
  if (
    value instanceof Uint8Array ||
    Object.prototype.toString.call(value) === "[object Uint8Array]"
  )
    return value as Uint8Array;
  if (Object.prototype.toString.call(value) === "[object ArrayBuffer]")
    return new Uint8Array(value as ArrayBuffer);
  if (
    Array.isArray(value) &&
    value.every((byte) => Number.isInteger(byte) && byte >= 0 && byte <= 255)
  )
    return Uint8Array.from(value as number[]);
  throw new Error(`The ${what} did not arrive as bytes.`);
}

export const attachments = {
  tags: async (id: string) =>
    z.array(z.string()).parse(await invoke("attachment_tags", { id })),
  setOrdinaryTag: async (id: string, tag: string, present: boolean) =>
    invoke("set_attachment_tag", { id, tag, present, ordinaryOnly: true }),
  setTagGroupValue: async (
    id: string,
    groupId: string,
    expectedTagId: string | null,
    nextTagId: string | null,
  ) =>
    z.array(z.string()).parse(
      await invoke("set_attachment_tag_group_value", {
        id,
        groupId,
        expectedTagId,
        nextTagId,
      }),
    ),

  async removeRemote(id: string, requestId: string) {
    return z
      .object({
        id: z.string(),
        display_name: z.string(),
        open_url: z.string(),
        message: z.string(),
      })
      .parse(await invoke("remove_remote_attachment", { id, requestId }));
  },
  async openRemovedRemote(url: string) {
    await invoke("open_removed_drive_file", { url });
  },
  async uploadDestination() {
    return attachmentUploadDestinationSchema.parse(
      await invoke("attachment_upload_destination"),
    );
  },
  async setUploadDestination(
    destination: DriveUploadDestination | null,
    account: string | null = null,
  ) {
    return attachmentUploadDestinationSchema.parse(
      await invoke("set_attachment_upload_destination", {
        destination,
        account,
      }),
    );
  },
  /**
   * `use_sync_uploads_folder`: new files go to the Uploads folder inside the
   * folder Workspace sync uses on Google Drive, with sync's own sign-in.
   */
  async useSyncUploadsFolder() {
    return attachmentUploadDestinationSchema.parse(
      await invoke("use_sync_uploads_folder"),
    );
  },
  async beginUpload(
    requestId: string,
    explicit: AttachmentUploadDestination | null,
  ) {
    return attachmentUploadDestinationSchema.parse(
      await invoke("begin_attachment_upload", { requestId, explicit }),
    );
  },
  async inspectDriveCopy(id: string) {
    return driveCopyInspectionSchema
      .nullable()
      .parse(await invoke("drive_uploaded_copy_status", { id }));
  },
  async cleanupReview(id: string) {
    return cleanupReviewSchema.parse(
      await invoke("attachment_cleanup_review", { id }),
    );
  },
  async purge(id: string) {
    return attachmentSchema.parse(await invoke("purge_attachment", { id }));
  },
  async checkDriveReference(id: string) {
    return driveAccessSchema.parse(
      await invoke("check_drive_reference", { id }),
    );
  },
  async recoverDriveReference(id: string, operationId: string) {
    return driveAccessSchema.parse(
      await invoke("recover_drive_reference", { id, operationId }),
    );
  },
  async cleanupReviews(offset: number) {
    return z
      .array(cleanupReviewSchema)
      .parse(await invoke("attachment_cleanup_reviews", { limit: 50, offset }));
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
  async chooseDriveFolder(operationId: string) {
    return z
      .object({
        destination: driveDestinationSchema,
        folder: z.object({
          id: z.string(),
          name: z.string(),
          can_add_children: z.boolean(),
        }),
        account: z.string().nullish(),
      })
      .parse(await invoke("select_drive_upload_folder", { operationId }));
  },
  async checkDriveUpload(requestId: string) {
    return z
      .object({
        state: z.enum(["pending", "uncertain", "completed", "cancelled"]),
        attachment: attachmentSchema.nullable(),
      })
      .parse(await invoke("check_drive_upload", { requestId }));
  },
  async preview(workspace: string, id: string, staticOnly?: true) {
    return previewSchema.parse(
      await invoke("attachment_preview", {
        workspace,
        id,
        ...(staticOnly && { staticOnly }),
      }),
    );
  },
  async merge(source: string, target: string, requestId: string) {
    return attachmentMergeSchema.parse(
      await invoke("merge_attachment", { source, target, requestId }),
    );
  },
  async duplicateGroups() {
    return z
      .array(duplicateAttachmentGroupSchema)
      .parse(await invoke("duplicate_attachment_groups"));
  },
  async mergeDuplicateGroup(
    snapshot: string,
    target: string,
    requestId: string,
  ) {
    return z.array(attachmentMergeSchema).parse(
      await invoke("merge_duplicate_attachment_group", {
        snapshot,
        target,
        requestId,
      }),
    );
  },
  async undoMerge(merge: AttachmentMerge) {
    await invoke("undo_attachment_merge", { merge });
  },
  async history(id: string) {
    return z
      .array(attachmentRevisionSchema)
      .parse(await invoke("attachment_history", { id }));
  },
  async updateContent(id: string, path: string) {
    return contentChangeSchema.parse(
      await invoke("update_attachment_content", { id, path }),
    );
  },
  async keepVersion(
    id: string,
    revision: string | undefined,
    label: string,
    expectedLocator: string,
  ) {
    return attachmentRevisionSchema.parse(
      await invoke("keep_attachment_version", {
        id,
        revision,
        label,
        expectedLocator,
      }),
    );
  },
  async restoreVersion(id: string, revision: string, expectedLocator: string) {
    return contentChangeSchema.parse(
      await invoke("restore_attachment_version", {
        id,
        revision,
        expectedLocator,
      }),
    );
  },
  async versionUri(id: string, revision: string) {
    return z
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
  /** The whole text of a small HTML report, for a static file-card still. */
  async html(workspace: string, id: string) {
    return z.string().parse(await invoke("attachment_html", { workspace, id }));
  },
  async openHtmlPreview(workspace: string, id: string) {
    return openHtmlPreviewSchema.parse(
      await invoke("open_html_preview", { workspace, id }),
    );
  },
  async closeHtmlPreview(token: string) {
    await invoke("close_html_preview", { token });
  },
  async openHtmlPreviewLink(token: string, url: string) {
    await invoke("open_html_preview_link", { token, url });
  },
  /** The bytes of a stored PDF, for the viewer to render. One raw binary response. */
  async pdf(workspace: string, id: string): Promise<Uint8Array> {
    return rawBytes(await invoke("attachment_pdf", { workspace, id }), "PDF");
  },
  /** The display text of a plain-text file: all of it, or its end when it is very long. */
  async text(workspace: string, id: string): Promise<string> {
    const bytes = rawBytes(
      await invoke("attachment_text", { workspace, id }),
      "text",
    );
    return new TextDecoder().decode(bytes);
  },
  /** The number of the first line `text` returns: 1, or after the lines a long log dropped. */
  async textFirstLine(workspace: string, id: string) {
    return z
      .number()
      .int()
      .min(1)
      .parse(await invoke("attachment_text_first_line", { workspace, id }));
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
  async driveInfo(id: string) {
    return driveReferenceSchema.parse(await invoke("drive_reference", { id }));
  },
  async driveConfiguration() {
    return driveConfigurationSchema.parse(await invoke("drive_configuration"));
  },
  async selectDrive(operationId: string) {
    return z
      .object({
        files: z.array(attachmentSchema),
        failures: z.array(z.string()),
      })
      .parse(await invoke("select_drive_files", { operationId }));
  },
  async cancelDriveSelection(operationId: string) {
    await invoke("cancel_drive_selection", { operationId });
  },

  async search(
    request: {
      search: string;
      state: AttachmentState;
      ticket: string | null;
      limit: number;
      offset: number;
      includeOwner?: boolean;
    },
    fileType: AttachmentBrowseType = "all",
    tagFilter?: LibraryTagFilter,
  ) {
    const { includeOwner, ...query } = request;
    return z.array(attachmentSearchResultSchema).parse(
      await invoke("search_attachments", {
        query,
        ...(includeOwner && { includeOwner }),
        ...(fileType !== "all" && { fileType }),
        ...(tagFilter && { tagFilter }),
      }),
    );
  },
  async searchFiles(
    search: string,
    state: AttachmentState,
    limit: number,
    fileType: AttachmentBrowseType,
    tagFilter?: LibraryTagFilter,
  ) {
    return attachmentFilesSearchSchema.parse(
      await invoke("search_files", {
        search,
        state,
        limit,
        ...(fileType !== "all" && { fileType }),
        ...(tagFilter && { tagFilter }),
      }),
    );
  },
  async recordPdfPages(workspace: string, id: string, pages: number) {
    await invoke("record_attachment_pdf_pages", { workspace, id, pages });
  },
  async recordOpen(workspace: string, id: string) {
    return z
      .string()
      .parse(await invoke("record_attachment_open", { workspace, id }));
  },
  async currentWork(
    fileType: AttachmentBrowseType,
    tagFilter?: LibraryTagFilter,
    includeStackMembers = false,
    foldedGroups: readonly (string | null)[] = [],
  ): Promise<AttachmentCurrentWork> {
    return attachmentCurrentWorkSchema.parse(
      await invoke(
        "current_work_attachments",
        fileType === "all" &&
          !tagFilter &&
          !includeStackMembers &&
          !foldedGroups.length
          ? undefined
          : {
              fileType,
              ...(tagFilter && { tagFilter }),
              ...(includeStackMembers && { includeStackMembers }),
              ...(foldedGroups.length > 0 && { foldedGroups }),
            },
      ),
    );
  },
  async browse(
    fileType: AttachmentBrowseType,
    sort: AttachmentBrowseSort,
    quarantined: boolean,
    offset: number,
    tagFilter?: LibraryTagFilter,
  ): Promise<AttachmentBrowsePage> {
    return attachmentBrowsePageSchema.parse(
      await invoke("browse_attachments", {
        fileType,
        sort,
        quarantined,
        limit: 50,
        offset,
        ...(tagFilter && { tagFilter }),
      }),
    );
  },
  async stackPage(
    scope: "recent" | "finished",
    fileType: AttachmentBrowseType,
    offset: number,
    tagFilter?: LibraryTagFilter,
  ): Promise<AttachmentBrowsePage> {
    return attachmentBrowsePageSchema.parse(
      await invoke("attachment_stack_page", {
        scope,
        fileType,
        offset,
        limit: 50,
        ...(tagFilter && { tagFilter }),
      }),
    );
  },
  async browseCounts(quarantined: boolean, tagFilter?: LibraryTagFilter) {
    return attachmentBrowseCountsSchema.parse(
      await invoke("attachment_browse_counts", {
        quarantined,
        ...(tagFilter && { tagFilter }),
      }),
    );
  },
  /** Which of these files' stored copies are gone or cut short on this computer. */
  async missing(ids: string[]) {
    return z
      .array(z.string())
      .parse(await invoke("missing_attachments", { ids }));
  },
  async homeSet(id: string) {
    return z
      .array(attachmentBrowseRowSchema)
      .parse(await invoke("attachment_home_set", { id }));
  },
  async contactSheet(
    source: AttachmentContactSheetSource,
    members?: readonly string[],
  ) {
    return z.array(attachmentBrowseRowSchema).parse(
      await invoke("attachment_contact_sheet", {
        source,
        ...(members && { members }),
      }),
    );
  },
  async finished(
    offset: number,
    fileType: AttachmentBrowseType,
    tagFilter?: LibraryTagFilter,
  ) {
    return z.array(attachmentBrowseRowSchema).parse(
      await invoke("finished_attachments", {
        limit: 50,
        offset,
        ...(fileType !== "all" && { fileType }),
        ...(tagFilter && { tagFilter }),
      }),
    );
  },
  async unused(
    offset: number,
    fileType: AttachmentBrowseType,
    tagFilter?: LibraryTagFilter,
  ) {
    return z.array(attachmentBrowseRowSchema).parse(
      await invoke("unused_attachments", {
        limit: 50,
        offset,
        ...(fileType !== "all" && { fileType }),
        ...(tagFilter && { tagFilter }),
      }),
    );
  },
  async rename(id: string, displayName: string, requestId: string) {
    return attachmentSchema.parse(
      await invoke("rename_attachment", { id, displayName, requestId }),
    );
  },
  async usage(id: string) {
    return attachmentUsageSchema.parse(
      await invoke("attachment_usage", { id }),
    );
  },
  async workspaceId() {
    return z
      .string()
      .min(1)
      .parse(await invoke("attachment_workspace_id"));
  },
  async uploadLimit() {
    return z
      .number()
      .int()
      .positive()
      .parse(await invoke("attachment_upload_limit"));
  },
  async setUploadLimit(bytes: number) {
    await invoke("set_attachment_upload_limit", { bytes });
  },
  async uri(id: string) {
    return z.string().parse(await invoke("attachment_uri", { id }));
  },
  async resolve(uri: string) {
    return attachmentSchema
      .extend({ kept_version: attachmentRevisionSchema.optional() })
      .parse(await invoke("resolve_attachment_uri", { uri }));
  },
  async forTicket(reference: string) {
    return z
      .array(attachmentSchema)
      .parse(await invoke("ticket_attachments", { reference }));
  },
  async recent() {
    return z
      .array(attachmentSchema)
      .parse(await invoke("list_attachments", { limit: 50, offset: 0 }));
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
  async upload(
    source: CaptureSource,
    requestId: string,
    onProgress: (value: UploadProgress) => void,
    destination?: DriveUploadDestination,
  ) {
    const progress = new Channel<unknown>();
    progress.onmessage = (value) => onProgress(progressSchema.parse(value));
    if (typeof source !== "string") {
      const limit = await attachments.uploadLimit();
      if (source.size > limit)
        throw new Error(
          `File exceeds the workspace upload limit of ${formatUploadLimit(limit)}. Choose a smaller file.`,
        );
      const bytes = new Uint8Array(await source.arrayBuffer());
      if (bytes.byteLength > limit)
        throw new Error(
          `File exceeds the workspace upload limit of ${formatUploadLimit(limit)}.`,
        );
      // Raw IPC avoids expanding screenshots into millions of JSON numbers.
      const metadata = JSON.stringify({
        filename: source.name,
        requestId,
        progress: progress.toJSON(),
        destination,
      }).replace(
        /[\u007f-\uffff]/g,
        (character) =>
          `\\u${character.charCodeAt(0).toString(16).padStart(4, "0")}`,
      );
      return attachmentSchema.parse(
        await invoke("capture_attachment", bytes, {
          headers: { "x-ticketd-upload": metadata },
        }),
      );
    }
    return attachmentSchema.parse(
      await invoke(destination ? "upload_drive_file" : "import_attachment", {
        source,
        requestId,
        progress,
        ...(destination ? { destination } : {}),
      }),
    );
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

function formatUploadLimit(bytes: number) {
  return `${bytes} bytes (${bytes / 1048576} MiB)`;
}
