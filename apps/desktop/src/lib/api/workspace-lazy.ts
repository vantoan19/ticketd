import { lazySchema } from "@/lib/api/lazy-schema";
import { z } from "zod";
import type { BackupInspection as WireBackupInspection } from "./bindings/BackupInspection";
import type { WorkspaceSummary as WireWorkspaceSummary } from "./bindings/WorkspaceSummary";
import type { ValidatedWire } from "./validated-wire";

const projectIconSchema = lazySchema(() =>
  z
    .object({
      mime: z.enum([
        "image/svg+xml",
        "image/png",
        "image/x-icon",
        "image/jpeg",
        "image/webp",
        "image/gif",
      ]),
      bytes: z.array(z.number().int().min(0).max(255)),
    })
    .nullable(),
);
export type ProjectFavicon = NonNullable<z.infer<typeof projectIconSchema>>;

const workspaceSummarySchema = lazySchema(() =>
  z.object({
    last_change: z.string().nullable(),
    tickets: z.number(),
    documents: z.number(),
    activities: z.number(),
    evidence: z.number(),
    projects: z.number(),
    plans: z.number(),
  }),
);
export type WorkspaceSummary = ValidatedWire<
  typeof workspaceSummarySchema,
  WireWorkspaceSummary
>;

const backupInspectionSchema = lazySchema(() =>
  z.object({
    path: z.string(),
    current: workspaceSummarySchema,
    attachment_content: z
      .object({
        container_version: z.number().nullable(),
        local_snapshots: z.number(),
        retained_files: z.number(),
        retained_bytes: z.number(),
        remote_references: z.number(),
        remote_bytes_included: z.boolean().optional(),
        remote_access_verified: z.boolean().optional(),
      })
      .optional(),
    check: z.discriminatedUnion("status", [
      z.object({
        status: z.literal("valid"),
        format_version: z.number(),
        summary: workspaceSummarySchema,
      }),
      z.object({
        status: z.literal("newer_format"),
        backup_version: z.number(),
        supported_version: z.number(),
      }),
      z.object({ status: z.literal("not_ticketd") }),
      z.object({
        status: z.literal("missing_tables"),
        tables: z.array(z.string()),
      }),
      z.object({ status: z.literal("current_workspace") }),
      z.object({ status: z.literal("damaged"), reason: z.string() }),
    ]),
  }),
);
export type BackupInspection = ValidatedWire<
  typeof backupInspectionSchema,
  WireBackupInspection
>;

export const workspaceLazyClient = {
  parseBackupInspection(raw: unknown) {
    return backupInspectionSchema.parse(raw);
  },
  parseProjectIcon(raw: unknown) {
    return projectIconSchema.parse(raw);
  },
};
