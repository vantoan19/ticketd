import { toFailure, type ReportedFailureCode } from "./bridge-failure";

/**
 * What a failure says to people, decided by its kind: a title naming what did
 * not happen ("Couldn't archive Docs launch"), one sentence with the plain cause
 * and what is safe, the next step, and the raw text for "Details" only.
 */
export type FailureDescription = {
  code: ReportedFailureCode;
  /** "Couldn't {verb} {object}", sentence case, no period. */
  title: string;
  /** The plain cause and what is safe, ending with a period. */
  sentence: string;
  /**
   * The next step: `retry` only when retrying can succeed; otherwise the fix
   * the caller offers (`reconnect`, `reload`, `choose_another`),
   * or nothing when only time or another place can fix it.
   */
  action: "retry" | "reconnect" | "reload" | "choose_another" | null;
  /** The raw message, for Details and Copy details. Never shown in the flow. */
  details: string;
  /** The prior Workspace saved before a replacement that could not be loaded. */
  safetyBackup?: string;
};

// Prefixes the core and the host put in front of a message; Details keeps them.
const hostPrefixes = [
  /^error:\s*/i,
  /^workspace database error:\s*/i,
  /^could not access workspace directory:\s*/i,
  /^attachment:\s*/i,
  /^drive:\s*/i,
  /^sync storage:\s*/i,
  /^storage:\s*/i,
  /^sync:\s*/i,
  /^backup or restore failed:\s*/i,
  /^invalid chat record:\s*/i,
  /^worktree:\s*/i,
  /^invalid batch:\s*/i,
  /^batch operation \d+:\s*/i,
];

/**
 * Host or core text made fit to read inside a sentence: trimmed, without
 * internal prefixes or CLI commands in backticks, capitalized, and ending with
 * a period, so it never runs into the next sentence.
 */
export function sentence(text: string): string {
  let result = text.trim();
  for (let changed = true; changed;) {
    changed = false;
    for (const prefix of hostPrefixes) {
      const next = result.replace(prefix, "");
      if (next !== result) {
        result = next;
        changed = true;
      }
    }
  }
  // "…restore it with `ticketd document restore T-1` first" → "…restore it first".
  result = result
    .replace(/\s*(?:,\s*)?(?:\bwith|\bor|\busing|\brun)?\s*`[^`]*`/g, "")
    .replace(/\s+/g, " ")
    .trim();
  if (!result) return "";
  result = result.charAt(0).toUpperCase() + result.slice(1);
  return /[.!?…]$/.test(result) ? result : `${result}.`;
}

function plainCause(
  code: ReportedFailureCode,
  message: string,
  readable: boolean,
  safetyBackup?: string,
): string {
  switch (code) {
    case "workspace_read_only":
      return "The workspace is read-only, so nothing changed.";
    case "workspace_locked":
      return "Another ticketd operation is using the workspace. Nothing changed.";
    case "disk_full":
      return "The disk is full, so nothing changed.";
    case "workspace_unreadable":
      return "ticketd can't read the workspace file. Nothing changed.";
    case "installed_workspace_unavailable":
      return safetyBackup
        ? "This Workspace was replaced. Its safety backup is available."
        : "This Workspace was replaced.";
    case "not_found":
      // The S3 bucket check says which bucket is missing, in words for people.
      return readable && sentence(message)
        ? sentence(message)
        : "It was deleted or moved.";
    case "conflict":
      return "It changed elsewhere since it was loaded. Nothing was overwritten.";
    case "project_archived":
      return message.trim();
    case "disk_nearly_full":
    case "chat_handover_pending":
      return sentence(message);
    // The core words a template's refusals for people.
    case "template":
    case "project_source_host_mismatch":
    case "project_checkout_required":
    case "worktree_selection_required":
    case "source_repository_not_listed":
    case "ticket_type":
    case "invalid_ticket_field":
      return sentence(message);
    case "damaged_upload": {
      // The core names the upload by its ID (a UUID, never user content).
      const id = message.match(
        /\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/i,
      )?.[0];
      return `A damaged upload${id ? ` (ID ${id})` : ""} stopped this. Its files were kept; repair or remove its folder in the Workspace's attachments folder, then try again.`;
    }
    case "too_large":
      return "The file is larger than the upload limit.";
    case "automation_run_automation_deleted":
      return "Its Automation was deleted.";
    case "automation_unfinished":
      return "Open the Automation and finish setting it up before running it again.";
    case "not_signed_in":
    case "unauthenticated":
      return "The account needs to be connected again.";
    case "drive_unconfigured":
      return "This build of ticketd has no Google Drive app configuration. Install a build with Google Drive enabled. Your local files are unaffected.";
    case "sign_in_cancelled":
      return "Sign-in wasn't finished in your browser, so nothing changed.";
    case "invalid_key":
      return "Paste the complete API key from the service.";
    case "sign_in_refused":
      return "Check the key’s access, or create a new one. Nothing was saved.";
    case "sign_in_rate_limited":
      return "The service asked ticketd to slow down. Wait a moment and try again.";
    case "sign_in_timeout":
      return "The service took too long to check the key. Try again.";
    case "sign_in_unavailable":
      return "ticketd couldn’t reach the service to check the key. Check the connection and try again.";
    case "sign_in_unexpected_reply":
      return "The service sent an unexpected reply while checking the key. Try again.";
    case "browser_requires_key":
      return "This service requires an API key.";
    case "browser_insecure_page":
      return "The service didn’t provide a secure sign-in page. You can use an API key.";
    case "browser_sign_in_unavailable":
      return "Check your connection and try again.";
    case "browser_open_failed":
      return "ticketd couldn’t open your system browser. Try again.";
    case "atlassian_admin_approval":
      return "Ask an Atlassian administrator to allow ticketd for your organization.";
    case "browser_sign_in_denied":
      return "You or your organization declined this sign-in. Nothing was saved.";
    case "browser_sign_in_cancelled":
      return "Sign-in was cancelled. Nothing was saved.";
    case "browser_sign_in_timeout":
      return "Sign-in timed out. Start again.";
    case "sign_in_no_compatible_tools":
      return "The service offered no compatible tools. Check for a ticketd update or contact your administrator.";
    case "browser_unexpected_reply":
      return "The service couldn’t finish sign-in. Try again.";
    case "keychain_unavailable":
      return "This computer’s keychain is unavailable. Check your keychain and try again.";
    case "keychain_locked":
      return "Unlock this computer’s keychain and try again.";
    case "sign_in_again":
      return "Sign in again in Settings → Plugins.";
    case "connector_changed":
      return "This connector changed while you were using it. Open Plugins again to check its sign-in.";
    case "connector_damaged":
      return "ticketd couldn’t read the saved connection. Its sign-in is unavailable.";
    case "linear_source_changed":
      return "The Linear ticket source changed or its saved key is unavailable. Open Plugins again to choose a sign-in.";
    case "linear_source_account_changed":
      return "Choose the ticket source’s verified sign-in in Settings → Plugins.";
    case "linear_publication_unavailable":
      return "Review Linear’s sign-in and issue creation tool in Settings → Plugins.";
    case "question_queue_full":
      return "This Chat already has eight open questions. Answer one before adding another.";
    case "not_configured":
      return "Configure the source before using it.";
    case "extension_crash_limit":
      return "The source extension stopped after repeated crashes.";
    case "plugin_already_added":
      return sentence(message);
    case "program_not_found":
      return "Install the program that this plugin runs, then try again.";
    case "program_unavailable":
      return "Check the program’s command and working folder, then try again.";
    case "extension_timeout_limit":
      return "The source extension stopped after repeated timeouts.";
    case "extension_approval_retired":
      return "This source was removed or replaced. Try again with the current program, or add the source again.";
    case "extension_shutdown_unconfirmed":
      return "Quit and restart ticketd. The source program may still be running.";
    case "extension_registration_changed":
      return "Quit and restart ticketd. The old program may still be running.";
    case "offline":
    case "unavailable":
      return "ticketd can't reach the service. Check the connection.";
    case "rate_limited":
      return "The service asked ticketd to slow down. Wait a moment.";
    case "forbidden":
      return "The account isn't allowed to do this.";
    case "cycle":
      return `${sentence(message)} Choose another ticket.`;
    case "publication_failed":
      return "The source refused the publication. Nothing was created. Try again.";
    case "publication_unresolved":
      return "The issue may already exist. Review the publication outcome before trying again.";
    case "publication_changed":
      return "The ticket changed since its preview, so nothing was sent. Review the updated preview before publishing.";
    case "publication_ineligible":
      return "This ticket cannot be published in its current state. Review the updated preview.";
    case "publication_different_content":
      return "The issue has different content from the text sent. Review the difference before attaching.";
    case "publication_unverified":
      return "The outcome could not be verified. The attempt stays unresolved. Check again when the source is available.";
    case "publication_candidates":
      return "Possible matching issues still need review. Attach a matching issue or check again.";
    case "publication_mismatch":
      return "The issue does not match this publication. Choose another issue.";
    case "publication_settled":
      return "This publication was resolved elsewhere. Reload to review its saved outcome.";
    case "publication_nothing_to_resolve":
      return "There is no unresolved publication to review. Reload the ticket.";
    case "publication_still_running":
      return "Publication is still running. Wait and check again.";
    default:
      // A caller whose host messages are worded for people (the S3 setup says
      // what to fix: a bad bucket name, a missing bucket) shows its own text.
      if (readable && code === "failed" && sentence(message))
        return sentence(message);
      // An unclassified host message can contain paths, diagnostics or secrets.
      // The write may have committed before its reply failed, so make no
      // claim that nothing changed; the action-specific title names the request.
      return "The result couldn't be confirmed. Check the saved state before trying again.";
  }
}

function nextStep(code: ReportedFailureCode): FailureDescription["action"] {
  switch (code) {
    case "invalid_key":
    case "sign_in_refused":
    case "browser_requires_key":
    case "browser_insecure_page":
    case "atlassian_admin_approval":
      return "choose_another";
    case "connector_changed":
    case "linear_source_changed":
      return "reload";
    case "linear_source_account_changed":
    case "linear_publication_unavailable":
    case "sign_in_again":
      return "reconnect";
    case "unrecognized":
    case "sign_in_no_compatible_tools":
    case "connector_damaged":
    case "extension_shutdown_unconfirmed":
    case "extension_registration_changed":
    case "not_configured":
    case "too_large":
      // Retrying cannot help and the Files page has no limit to change: the text says it.
      return null;
    case "not_signed_in":
    case "unauthenticated":
      return "reconnect";
    case "conflict":
    case "review_changed":
    case "source_repository_not_listed":
    case "project_checkout_required":
    case "publication_changed":
    case "publication_ineligible":
    case "publication_settled":
    case "publication_nothing_to_resolve":
    case "publication_still_running":
    case "publication_unverified":
    case "publication_unresolved":
      return "reload";
    case "cycle":
    case "ticket_type":
    case "not_found":
    case "publication_mismatch":
    case "worktree_selection_required":
      return "choose_another";
    case "automation_run_automation_deleted":
    case "automation_unfinished":
    case "chat_handover_pending":
    case "question_queue_full":
    case "forbidden":
    case "drive_unconfigured":
    case "project_archived":
    case "disk_nearly_full":
    case "project_source_host_mismatch":
    case "workspace_unreadable":
    case "installed_workspace_unavailable":
    case "publication_different_content":
    case "publication_candidates":
      return null;
    default:
      return "retry";
  }
}

/**
 * Describes a failure for people. `action` is what did not happen, as a verb
 * phrase: "archive Docs launch", "save the title", "load Documents".
 * `readable` says the host worded an unclassified (`failed`) message for people
 * and names what to fix, so it is the sentence instead of the generic one.
 */
export function describeFailure(
  reason: unknown,
  action: string,
  { readable = false }: { readable?: boolean } = {},
): FailureDescription {
  const failure = toFailure(reason);
  const code = failure.kind;
  return {
    code,
    title:
      code === "installed_workspace_unavailable"
        ? "Couldn't load the replacement Workspace"
        : code === "extension_registration_changed"
          ? "Source registration changed"
          : `Couldn't ${action}`,
    sentence:
      // A read commits nothing, so an unclassified one can say so.
      code === "failed" && !readable && action.startsWith("load ")
        ? "Nothing was changed. Try again, or open Details to see why."
        : plainCause(code, failure.message, readable, failure.safetyBackup),
    action: nextStep(code),
    details: failure.message,
    ...(code === "installed_workspace_unavailable" &&
      failure.safetyBackup && { safetyBackup: failure.safetyBackup }),
  };
}

/**
 * The same failure as one line, for places that hold a single string (a
 * tooltip, a status caption, an aria-label): "Couldn't save the title. The
 * workspace is read-only, so nothing changed."
 */
export function failureText(reason: unknown, action: string): string {
  const { title, sentence } = describeFailure(reason, action);
  return `${title}. ${sentence}`;
}

/** Report a retired refresh without offering to replay it under the old approval. */
export function describeSourceRefreshFailure(
  reason: unknown,
  action: string,
): FailureDescription {
  const failure = describeFailure(reason, action);
  if (failure.code !== "extension_approval_retired") return failure;
  return {
    ...failure,
    sentence:
      "This source was removed or replaced. Changes from the old program were discarded. Use the current program or add the source again.",
    action: null,
  };
}
