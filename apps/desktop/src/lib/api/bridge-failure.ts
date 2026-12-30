import {
  invoke as tauriInvoke,
  type InvokeArgs,
  type InvokeOptions,
} from "@tauri-apps/api/core";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { BridgeCommand } from "./bridge-commands";
import { z } from "zod";
import {
  reportWorkspaceFailure,
  type WorkspaceState,
} from "@/lib/workspace-state";

/** Every kind of failure the core reports across the bridge. */
export const failureCodes = [
  // The core's failure kinds (`ticketd_core::FailureKind`).
  "workspace_read_only",
  "workspace_unreadable",
  "workspace_locked",
  "installed_workspace_unavailable",
  "disk_full",
  "not_found",
  "cycle",
  "conflict",
  "invalid_project_remote",
  "project_remote_taken",
  "project_archived",
  "project_source_host_mismatch",
  "project_checkout_required",
  "worktree_selection_required",
  "source_repository_not_listed",
  "damaged_upload",
  "too_large",
  "not_signed_in",
  "offline",
  "batch_operation",
  "review_changed",
  "review_mode",
  "automation_run_automation_deleted",
  "automation_unfinished",
  "publication_ineligible",
  "publication_failed",
  "publication_unresolved",
  "publication_nothing_to_resolve",
  "publication_still_running",
  "publication_unverified",
  "publication_mismatch",
  "publication_different_content",
  "publication_candidates",
  "publication_settled",
  "publication_changed",
  "rejected",
  "unauthenticated",
  "forbidden",
  "rate_limited",
  "unavailable",
  "extension_crash_limit",
  "extension_timeout_limit",
  "extension_approval_retired",
  "extension_shutdown_unconfirmed",
  "extension_registration_changed",
  "refresh_canceled",
  "protocol",
  "unsupported",
  "invalid_configuration",
  "unknown_provider",
  "not_configured",
  "incompatible_contract",
  // A folder that cannot be added as a ticket source, and an approval that is out of date.
  "not_a_folder",
  "no_manifest",
  "needs_newer_ticketd",
  "invalid_manifest",
  "expired",
  // Google sign-in: a build without the Drive app configuration, and a
  // sign-in that was closed, cancelled or timed out.
  "drive_unconfigured",
  "sign_in_cancelled",
  // Connector key validation, connection, and storage.
  "invalid_key",
  "sign_in_refused",
  "sign_in_rate_limited",
  "sign_in_timeout",
  "sign_in_unavailable",
  "sign_in_unexpected_reply",
  "browser_requires_key",
  "browser_insecure_page",
  "browser_sign_in_unavailable",
  "browser_open_failed",
  "browser_sign_in_denied",
  "atlassian_admin_approval",
  "browser_sign_in_cancelled",
  "browser_sign_in_timeout",
  "browser_unexpected_reply",
  "sign_in_no_compatible_tools",
  "keychain_unavailable",
  "keychain_locked",
  "sign_in_again",
  "connector_changed",
  "connector_damaged",
  "program_unavailable",
  "linear_source_changed",
  "linear_source_account_changed",
  "linear_publication_unavailable",
  "question_queue_full",
  "failed",
] as const;
export type FailureCode = (typeof failureCodes)[number];
export type ReportedFailureCode = FailureCode | "unrecognized";

export const chatFailureCodes = [
  "stale",
  "gone",
  "failed",
  "workspace_locked",
  "project_archived",
  "worktree_selection_required",
  "document_source_not_saved",
  "contact_lost",
  "unconfirmed",
] as const;
export type ChatFailureCode =
  (typeof chatFailureCodes)[number] | "unrecognized";

/** The failures about the whole workspace rather than one change: the workspace band shows them. */
export const workspaceFailureCodes = [
  "workspace_read_only",
  "workspace_unreadable",
  "workspace_locked",
  "disk_full",
] as const satisfies readonly FailureCode[];
export type WorkspaceFailureCode = (typeof workspaceFailureCodes)[number];

export function isWorkspaceCode(code: string): code is WorkspaceFailureCode {
  return (workspaceFailureCodes as readonly string[]).includes(code);
}

/**
 * A bridge failure with the kind the core reported, so callers never read its
 * message to decide. An unrecognized wire code carries no recovery instruction. The
 * message is the raw cause: show it only under "Details" (see describeFailure).
 */
export class BridgeFailure extends Error {
  /** The exact band raised by this rejection; a later failure must survive recovery. */
  workspaceFailure: WorkspaceState = null;

  constructor(
    readonly code: ReportedFailureCode,
    message: string,
    /** For `batch_operation`, which operation of the batch was rejected. */
    readonly index: number | null = null,
    /** For `invalid_configuration`, problems with settings or the whole form. */
    readonly fields: {
      field?: string | null | undefined;
      message: string;
    }[] = [],
    /** For `batch_operation`, the kind of the rejected operation's failure. */
    readonly causeCode: ReportedFailureCode | null = null,
    /** For an installed replacement that could not be loaded. */
    readonly safetyBackup?: string,
  ) {
    super(message);
  }

  /** The kind that decides the words: a batch reports its rejected operation's kind. */
  get kind(): ReportedFailureCode {
    return this.code === "batch_operation" && this.causeCode
      ? this.causeCode
      : this.code;
  }

  /** The message alone, so older `String(reason)` call sites never show "Error:". */
  override toString(): string {
    return this.message;
  }
}

const failureSchema = lazySchema(() => {
  const reportedCode = z.union([
    z.enum(failureCodes),
    z.enum(chatFailureCodes).transform(() => "failed" as const),
    z.string().transform(() => "unrecognized" as const),
  ]);
  return z.object({
    code: reportedCode,
    index: z.number().nullish(),
    cause: reportedCode.nullish().catch(null),
    safety_backup: z.string().optional(),
    message: z.string(),
    fields: z
      .array(z.object({ field: z.string().nullish(), message: z.string() }))
      .nullish(),
  });
});

/** Reads what a command rejected with; anything unstructured is a plain failure. */
export function toFailure(reason: unknown): BridgeFailure {
  if (reason instanceof BridgeFailure) return reason;
  const parsed = failureSchema.safeParse(reason);
  if (parsed.success)
    return new BridgeFailure(
      parsed.data.code,
      parsed.data.message,
      parsed.data.index ?? null,
      parsed.data.fields ?? [],
      parsed.data.cause ?? null,
      parsed.data.safety_backup ?? undefined,
    );
  return new BridgeFailure(
    "failed",
    reason instanceof Error ? reason.message : String(reason),
  );
}

/**
 * Awaits a command that reports structured failures. A workspace-level failure
 * (read-only, locked, unreadable, disk full) also raises the workspace band.
 */
export async function structured<T>(call: Promise<T>): Promise<T> {
  let result: T;
  try {
    result = await call;
  } catch (reason) {
    const failure = toFailure(reason);
    if (isWorkspaceCode(failure.kind))
      failure.workspaceFailure = reportWorkspaceFailure(
        failure.kind,
        failure.message,
      );
    throw failure;
  }
  return result;
}

/** Calls a desktop command; every rejection arrives as a BridgeFailure. */
export function invoke<T>(
  ...call: [command: BridgeCommand, args?: InvokeArgs, options?: InvokeOptions]
): Promise<T> {
  // Passes on exactly the arguments given, as a direct call would.
  return structured(tauriInvoke<T>(...call));
}
