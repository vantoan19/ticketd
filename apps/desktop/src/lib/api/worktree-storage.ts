import { z } from "zod";
import type { AppliedStorageReview as WireApplied } from "@/lib/api/bindings/AppliedStorageReview";
import type { StorageDepth as WireDepth } from "@/lib/api/bindings/StorageDepth";
import type { StorageItem as WireItem } from "@/lib/api/bindings/StorageItem";
import type { StorageReview as WireReview } from "@/lib/api/bindings/StorageReview";
import type { StorageRow as WireRow } from "@/lib/api/bindings/StorageRow";
import type { StorageSnapshot as WireSnapshot } from "@/lib/api/bindings/StorageSnapshot";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ValidatedWire } from "@/lib/api/validated-wire";

const storageItemSchema = lazySchema(() =>
  z.object({ kind: z.enum(["worktree", "chat_folder"]), id: z.uuid() }),
);

const storageBlockerSchema = lazySchema(() =>
  z.enum([
    "active_use",
    "local_changes",
    "unverified",
    "missing",
    "moved",
    "removed",
    "partial_removal",
    "detached_head",
    "git_locked",
    "git_operation",
    "unsupported_submodule",
    "hidden_index_changes",
    "filesystem_boundary",
    "git_unavailable",
    "ignored_files",
    "no_build_files",
  ]),
);

const storageRowSchema = lazySchema(() =>
  z.object({
    item: storageItemSchema,
    owner: z.string(),
    branch: z.string().nullable(),
    path: z.string(),
    bytes: z.number().nonnegative().nullable(),
    measured_at: z.iso.datetime({ offset: true }).nullable(),
    last_file_edit: z.iso.datetime({ offset: true }).nullable(),
    reclaimable_bytes: z.number().nonnegative(),
    blocker: storageBlockerSchema.nullable(),
    keep: z.boolean(),
    cleanup_at: z.iso.datetime({ offset: true }).nullable(),
  }),
);

const storageSnapshotSchema = lazySchema(() =>
  z.object({
    rows: z.array(storageRowSchema),
    bytes: z.number().nonnegative(),
    reclaimable_bytes: z.number().nonnegative(),
    unmeasured: z.number().int().nonnegative(),
  }),
);

const storageDepthSchema = lazySchema(() =>
  z.enum(["build_files", "everything"]),
);

const storageReviewSchema = lazySchema(() =>
  z.object({
    depth: storageDepthSchema,
    entries: z.array(
      z.object({
        item: storageItemSchema,
        removal_depth: storageDepthSchema.nullable(),
        bytes: z.number().nonnegative().nullable(),
        removed_paths: z.array(z.string()),
        kept_paths: z.array(z.string()),
        blocker: storageBlockerSchema.nullable(),
        fingerprint: z.string().nullable(),
      }),
    ),
  }),
);

const storageFreeSchema = lazySchema(() =>
  z.object({
    outcomes: z.array(
      z.discriminatedUnion("kind", [
        z.object({
          kind: z.literal("freed"),
          item: storageItemSchema,
          bytes: z.number().nonnegative(),
        }),
        z.object({
          kind: z.literal("stayed"),
          item: storageItemSchema,
          blocker: storageBlockerSchema,
        }),
        z.object({ kind: z.literal("review_again"), item: storageItemSchema }),
        z.object({ kind: z.literal("failed"), item: storageItemSchema }),
      ]),
    ),
    snapshot: storageSnapshotSchema,
  }),
);

export type StorageItem = ValidatedWire<typeof storageItemSchema, WireItem>;
export type StorageRow = ValidatedWire<typeof storageRowSchema, WireRow>;
export type StorageSnapshot = ValidatedWire<
  typeof storageSnapshotSchema,
  WireSnapshot
>;
export type StorageDepth = ValidatedWire<typeof storageDepthSchema, WireDepth>;
export type StorageBlocker = z.infer<typeof storageBlockerSchema>;
export type StorageReview = ValidatedWire<
  typeof storageReviewSchema,
  WireReview
>;
export type AppliedStorageReview = ValidatedWire<
  typeof storageFreeSchema,
  WireApplied
>;
export type StorageOutcome = AppliedStorageReview["outcomes"][number];

export function storageItemKey(item: StorageItem) {
  return `${item.kind}:${item.id}`;
}

export const storageApi = {
  async openFolder(item: StorageItem) {
    await invoke("storage_open_folder", { item });
  },
  async snapshot() {
    return storageSnapshotSchema.parse(await invoke("storage_snapshot"));
  },
  async measure(items: StorageItem[]) {
    return storageSnapshotSchema.parse(
      await invoke("storage_measure", { items }),
    );
  },
  async keep(id: string, keep: boolean) {
    return storageSnapshotSchema.parse(
      await invoke("storage_keep", { id, keep }),
    );
  },
  async review(items: StorageItem[], depth: StorageDepth) {
    return storageReviewSchema.parse(
      await invoke("storage_review", { items, depth }),
    );
  },
  async free(review: StorageReview): Promise<AppliedStorageReview> {
    return storageFreeSchema.parse(await invoke("storage_free", { review }));
  },
};
