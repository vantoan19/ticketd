import {
  emptyCopy as bootEmptyCopy,
  formatEmptyCopy,
  type BootEmptyView,
  type EmptyCopy,
} from "@/lib/empty-copy";

/*
 * Empty-state words for lazy views (DESIGN.md section 12, proposal P9).
 * Excluded from `app-lib` so non-boot views pull this copy on demand.
 */
const VIEW_COPY = {
  "ticket-tag-groups": {
    title: "No groups yet",
    sentence:
      "For example, use a Type group for Bug, Design and Enhancement tags.",
  },
  "workspace-first-run": {
    title: "Your workspace is ready",
    sentence: "Tickets stay on this computer until you turn on sync.",
    action: "New ticket",
  },
  "tickets-failed": {
    title: "Couldn't load tickets",
    sentence: "Nothing changed. Retry to read the list again.",
    action: "Retry",
  },
  "plan-start": {
    title: "No tickets yet",
    sentence:
      "Let an agent break the spec into tickets, or add tickets you already have.",
    action: "Add tickets",
  },
  "board-column": { title: "No tickets", sentence: "" },
  "board-column-filtered": { title: "No matches", sentence: "" },
  "inbox-caught-up": {
    title: "You're all caught up",
    sentence:
      "Approvals, reviews and reminders land here first, then updates from your agents on tickets you follow.",
    action: "Show read entries",
  },
  plans: {
    title: "No Plans yet",
    sentence: "A Plan groups the tickets that ship together.",
  },
  "plans-archived": {
    title: "No archived Plans",
    sentence: "Plans you archive wait here.",
  },
  "projects-active": {
    title: "No active projects",
    sentence:
      "Archived projects wait under Archived. Projects you create or reactivate appear here.",
  },
  "projects-archived": {
    title: "No archived projects",
    sentence: "Projects you archive wait here.",
  },
  projects: {
    title: "No projects yet",
    sentence: "A project is a repository on this computer.",
    action: "New project",
  },
  "documents-recent": {
    title: "No recently opened Documents",
    sentence: "Documents you open appear here.",
  },
  "documents-all": {
    title: "No Documents yet",
    sentence: "Documents you create appear here.",
  },
  "whiteboards-trash": {
    title: "Trash is empty",
    sentence:
      "Notes and boards you move to Trash stay here until you restore them.",
  },
  "documents-trash": {
    title: "Trash is empty",
    sentence: "Documents you move to Trash wait here.",
  },
  attachments: {
    title: "No files yet",
    sentence: "Files you attach to tickets and Documents appear here.",
  },
  "attachments-search": {
    title: "No files match “{query}”",
    sentence: "Searched file names, tickets and Plans in {name}.",
    action: "Clear search",
  },
  "attachments-in-use": {
    title: "No files in use",
    sentence: "Files a ticket or Document links to appear here.",
    action: "Show all files",
  },
  "attachments-unused": {
    title: "No unused files",
    sentence: "Files no ticket or Document links to appear here.",
    action: "Show all files",
  },
  "attachments-quarantine": {
    title: "Quarantine is empty",
    sentence:
      "Files you clean up wait here until you restore them or delete them permanently.",
    action: "Show all files",
  },
  "attachments-select": {
    title: "Choose a file, or a stack to see it as a contact sheet.",
    sentence: "",
  },
  "workspace-graph": {
    title: "Nothing connected yet",
    sentence:
      "Tickets, Documents and Plans appear here once they link to each other.",
    action: "Open All tickets",
  },
  chats: {
    title: "No Chats yet",
    sentence: "A Chat runs an agent on your tickets and code.",
    action: "New Chat",
  },
  "chats-trash": {
    title: "Trash is empty",
    sentence: "Chats you move to Trash wait here.",
  },
  "chats-archived": {
    title: "Archived Chats wait here until you unarchive them.",
    sentence: "",
  },
  automations: {
    title: "No Automations yet",
    sentence: "An Automation runs steps on your tickets for you.",
  },
  agents: {
    title: "No agents yet",
    sentence:
      "An agent supplies the instructions and tools for an Automation step.",
  },
  "automation-runs": {
    title: "No runs yet",
    sentence: "Run an Automation to see its progress and history here.",
  },
  "settings-search": {
    title: "No settings match “{query}”",
    sentence: "Try another word, such as theme, sync or backup.",
  },
  "settings-shortcuts-search": {
    title: "No shortcuts match “{query}”",
    sentence: "Try a key's name, such as Enter or Escape.",
  },
  "diagnostics-errors": {
    title: "No recent errors",
    sentence: "Warnings and errors ticketd logs appear here.",
  },
  cleanup: {
    title: "No unused files",
    sentence: "Files no ticket or Document uses show up here.",
  },
} satisfies Record<string, EmptyCopy>;

export type EmptyView = BootEmptyView | keyof typeof VIEW_COPY;
export type { EmptyCopy };

/** The words for an empty view, with its placeholders filled. */
export function emptyCopy(
  view: EmptyView,
  values: { query?: string; name?: string; filters?: number } = {},
): EmptyCopy {
  if (view in VIEW_COPY) {
    return formatEmptyCopy(VIEW_COPY[view as keyof typeof VIEW_COPY], values);
  }
  return bootEmptyCopy(view as BootEmptyView, values);
}
