import { invoke, type InvokeArgs } from "@tauri-apps/api/core";
import { vi } from "vitest";
import type { GithubIntegration } from "@/lib/api/github";
import type { AttachmentFamily } from "@/lib/api/attachments";
import type { Ticket } from "@/lib/api/client";

const emptyPage = { items: [], next_offset: null };
const emptyPlanCounts = {
  todo: 0,
  in_progress: 0,
  in_review: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
};
const idleGithub: GithubIntegration = {
  id: "github",
  hosts: [
    { host: "github.com", state: "not_signed_in", login: null, message: null },
  ],
  repositories: [],
  migration_notices: [],
};

export function sidebarCountsFixture(
  tickets: readonly Pick<Ticket, "project_id" | "trashed">[] = [],
) {
  return {
    unread_inbox: 0,
    ready: 0,
    in_progress: 0,
    has_projectless_tickets: tickets.some(
      (ticket) => ticket.project_id === null && !ticket.trashed,
    ),
  };
}

/**
 * Quiet answers for the read commands every screen issues in the background,
 * so a test only spells out the data it cares about. A command not listed here
 * is recorded in `unknownCommands`; the test's `afterEach` asserts that list is
 * empty, so a changed bridge contract fails the test instead of rendering an
 * error state the test never looks at.
 */
export const unknownCommands: string[] = [];

export function bridgeDefault(
  command: string,
  args?: {
    id?: string;
    ids?: string[];
    reference?: string;
    withContinuation?: boolean;
  },
): unknown {
  switch (command) {
    case "today_planning_settings":
      return {
        helper: null,
        fallback_app: null,
        weekday: false,
        weekday_minute: 480,
        hidden: false,
        start_on_today: false,
      };
    case "today_planning":
      return {
        settings: bridgeDefault("today_planning_settings"),
        turn: null,
        suggestions: [],
        has_pending_suggestions: false,
        step: null,
        resets_at: null,
      };
    case "plan_review":
      return {
        plan_id: args?.id ?? "",
        once: false,
        agent: null,
        can_choose: false,
        open: [],
        done: 0,
        report: null,
        accepted: null,
        changed: null,
        request: null,
        writing: null,
        starts_here: false,
      };
    case "plan_report_switches":
    case "waiting_plan_reports":
      return [];
    case "today_choices":
      return { items: [], has_more: false };
    case "today_list":
      return { day: "2026-12-29", next_read_ms: 60_000, rows: [] };
    case "plugin:webview|set_webview_zoom":
    case "set_active_project_context":
    case "source_extension_pending":
      return null;
    case "proposal_list":
    case "revision_list":
      return [];
    case "quick_capture_settings":
      return {
        trayEnabled: true,
        keepInTrayOnClose: true,
        shortcut: "Alt+Shift+T",
      };
    case "quick_capture_shortcut_status":
      return { configured: "Alt+Shift+T", active: true, error: null };
    case "quick_capture_screen_permission":
      return { supported: false, status: "unknown" };
    case "attachment_upload_destination":
      return { kind: "local" };
    case "attachment_upload_limit":
      return 104857600;
    case "workspace_instructions":
      return {
        active_guide_id: null,
        guides: [],
        trashed_guide: null,
        topics: [],
      };
    case "artifact_attempts":
    case "artifact_library_attempts":
    case "chat_artifacts":
      return [];
    case "artifact_library":
      return { entries: [], total: 0 };
    case "artifact_library_filters":
      return {
        authors: [],
        by_person: false,
        tags: [],
        tickets: [],
        plans: [],
        projects: [],
      };
    case "artifact_older_count":
      return { files: 0, grouped: 0 };
    case "artifact_card":
      return null;
    case "design_picture":
      return { status: "unavailable" };
    case "retry_workspace_open":
      return null;
    case "workspace_upgrade_state":
      return { revision: 0, state: "idle" };
    case "workspace_needs_upgrade":
      return "none";
    case "workspace_location":
      return "/tmp/ticketd-test/workspace.sqlite3";
    case "attachment_workspace_id":
      return "workspace-test";
    // Attachments settings reads it on open to gate the Google Drive tile.
    case "drive_configuration":
      return { configured: false, message: "" };
    case "activity_update_count":
      return 0;
    case "plan_record":
      return {
        plan_id: "",
        latest_update: null,
        update_count: 0,
        event_count: 0,
        seen_through: null,
        unread: false,
        evidence: {
          items: [],
          total: 0,
          ordinary_total: 0,
          proof: [],
          pull_requests: [],
        },
        files: [],
      };
    case "plan_record_feed":
    case "linked_artifacts":
      return [];
    case "plan_evidence_page":
      return { items: [], total: 0, proof: [], pull_requests: [] };
    case "get_plan_update":
    case "latest_update":
    case "latest_review_report":
    case "get_activity":
    case "classify_github_pull_request":
      return null;
    case "chat_advice":
    case "ticket_discussion_origins":
      return [];
    case "discussion_agent_requests":
    case "discussion_change_requests":
    case "agent_context_preview":
    case "agent_list":
    case "project_agents":
    case "agent_chats":
    case "agent_work":
    case "chat_message_references":
      return [];
    case "chat_source":
    case "discussions_seen":
      return null;
    case "discussion_history":
      return "no_agent";
    case "source_discussions":
    case "file_discussions":
      return { discussions: [], next_offset: null };
    case "document_context_links":
      return [[], []];
    case "document_row":
      return {
        id: args?.id ?? "",
        heading: "",
        plans: [],
        tickets: [],
        tags: [],
      };
    case "chat_overview":
      return { needs_you: 0, unread: 0, app_icon: 0, working: 0 };
    case "plan_flow":
      return {
        members: [],
        work: { lanes: [[], [], []], edges: [], undrawn: 0, tickets: {} },
        omitted: false,
      };
    case "ticket_peek_counts":
      return { linked: 0, files: 0 };
    case "ticket_mention_passages":
      return { items: [], next_offset: null };
    case "ticket_document_mentions":
    case "ticket_backlinks":
    case "ticket_evidence_page":
      return { items: [], total: 0 };
    case "chat_set_notify":
    case "automation_run_taken_over_in":
      return null;
    case "inbox_attention":
      return { entries: [], reviews: [], reminders: [] };
    case "chat_list_attention":
      return { active: [], archived: [] };
    case "workspace_statuses":
      return { own: false, statuses: [] };
    case "workflow_setup":
      return { ticket_types: [] };
    case "template_library":
    case "template_drafts":
    case "saved_templates":
      return [];
    case "send_back_destination":
      return "In progress";
    case "board_status_layout":
      return { scope: "kinds", columns: [] };
    case "held_agent_filter_choices":
    case "chat_list":
    case "chat_harnesses":
    case "chat_harness_snapshots":
    case "chat_harness_usage_cached":
    case "chat_linked_to":
    case "chat_ticket_agents":
    case "automation_agent_list":
    case "automation_list":
    case "automation_run_list":
    case "automation_run_list_all":
    case "automation_run_list_for_step":
    case "automation_run_list_for_ticket":
    case "agents_questions":
    case "step_automations":
    case "step_states":
    case "workspace_status_columns":
    case "workspace_field_columns":
    case "excluded_project_fields":
    case "workspace_fields":
    case "list_projects":
    case "project_instructions_summaries":
    case "list_plans":
    case "find_tickets":
    case "search_tickets":
    case "recent_documents":
    case "search_documents":
    case "all_documents":
    case "finished_documents":
    case "unlinked_documents":
    case "documents_by_title":
    case "pinned_documents":
    case "activity_feed":
    case "ticket_history":
    case "ticket_pull_request_attention":
    case "list_evidence":
    case "ticket_attachments":
    case "plan_activity":
    case "plan_files":
    case "list_attachments":
    case "search_attachments":
    case "finished_attachments":
    case "unused_attachments":
    case "missing_attachments":
    case "attachment_home_set":
    case "attachment_tags":
    case "attachment_contact_sheet":
    case "inbox":
    case "search_tags":
    case "source_conversation":
    case "source_repository_routes":
    case "project_source_candidates":
    case "sync_conflicts": // without sync: nothing to review, every file local
    case "sync_notices":
    case "sync_devices": // without sync: no other computers
    case "attachment_availability":
    case "list_trash":
    case "source_configuration_summary":
    case "list_plugin_connectors":
    case "list_recent_connector_calls":
    case "list_sources": // no built-in source unless a test supplies one
    case "terminal_list":
    case "terminal_running_for_owner":
    case "terminal_running_in_folder":
      return [];
    case "terminal_settings":
      return { default_folder: null };
    case "terminal_close_owner":
    case "terminal_close_in_folder":
    case "browser_close_owner_tabs":
      return 0;
    case "browser_is_supported":
      return true;
    case "preview_chat_workflow_guide":
      return {
        guide: null,
        source: { kind: "workspace" },
        project: null,
        workspace_guide_title: null,
      };
    case "browse_attachments":
    case "attachment_stack_page":
      return { rows: [], next_offset: null };
    case "ticket_tag_vocabulary":
      return { groups: [], tags: [], read_only: false };
    case "search_files":
      return { names: [], homes: [], names_count: 0, work_count: 0 };
    case "record_ticket_opened":
      return null;
    case "record_attachment_open":
      return "2026-11-28T00:00:00.000Z";
    case "attachment_browse_counts":
      return {
        all: 0,
        pictures: 0,
        pdfs: 0,
        reports: 0,
        text: 0,
        archives: 0,
        video: 0,
        quarantined: 0,
      };
    case "current_work_attachments":
      return {
        groups: [],
        current: 0,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    case "count_tickets":
      return {
        total: 0,
        todo: 0,
        in_progress: 0,
        in_review: 0,
        done: 0,
        canceled: 0,
        duplicate: 0,
      };
    case "sync_status":
      // This Workspace does not sync unless a test says so.
      return {
        connection: "not_connected",
        account: null,
        provider: "google_drive",
        s3: null,
        folder: null,
        state: "saved_locally",
        last_synced_at: null,
        pending_uploads: [],
        attachment_downloads: { count: 0, bytes_left: 0 },
        needs_review: [],
        recovery: null,
        first_sync: null,
      };
    case "sync_settings":
      return {
        desktop_name: "Laptop",
        device_code: "KQ",
        poll_interval_secs: 60,
        attachment_download: "automatic",
      };
    case "get_github_repositories":
      return {
        id: idleGithub.id,
        repositories: idleGithub.repositories,
        project_sites_without_rules: [],
        has_tracked_tickets: false,
      };
    case "get_github_readiness":
      return {
        hosts: idleGithub.hosts,
        migration_notices: idleGithub.migration_notices,
      };
    case "source_refresh_activity":
      return { generation: 0, finished: 0, connections: {} };
    case "source_health":
      return { refreshing: false, sources: [] };
    case "preview_publication":
      // GitHub is not connected unless a test says so.
      return {
        reference: args?.reference ?? "",
        provider: "github",
        provider_name: "GitHub",
        destination: null,
        destinations: [],
        title: "",
        body: "",
        fingerprint: "0000000000000000",
        eligibility: {
          kind: "ineligible",
          reason: "source_not_connected",
          message: "connect GitHub first",
        },
        attempt: null,
      };
    case "count_by_source":
      return { all: 0, local: 0, providers: {} };
    case "sidebar_counts":
      return sidebarCountsFixture();
    case "is_following":
      return false;
    case "detect_project_remote":
      return { suggested: null, candidates: [] };
    case "reminder":
    case "project_icon": // no favicon: the letter tile
      return null;
    case "restore_points":
      return { points: [], total_bytes: 0 };
    case "daily_restore_point_status":
      return { revision: 0, running: false, failure: null };
    case "current_work_documents":
      return { groups: [], finished: 0, unlinked: 0, trashed: 0 };
    case "workspace_info":
      return {
        path: "/data/ticketd/workspace.sqlite3",
        tickets: 0,
        projects: 0,
        documents: 0,
        active_plans: 0,
        size_bytes: 4096,
        format_version: 26,
      };
    case "first_agent_update":
      return null;
    // Today lists the Designs that wait for an answer.
    case "design_conversation":
      return { entries: [], before: null, chapters: [], open: 0 };
    case "design_questions_open":
      return [];
    case "find_ticket_rows":
      return args?.withContinuation ? { rows: [], next_offset: null } : [];
    case "check_cli":
      return {
        found: false,
        on_path: false,
        path: null,
        version: null,
        version_matches: null,
        workspace_path: null,
        workspace_matches: null,
        app_version: "0.1.0",
        app_workspace_path: null,
        suggested_directory: "~/.local/bin",
      };
    case "notification_permission":
      return { state: "allowed", reported: false, settings: false };
    case "agent_skills":
      return [];
    case "diagnostics_log_level":
      return {
        level: "info",
        debug: false,
        env_override: null,
        report_started_at: null,
      };
    case "active_plan_counts":
      return Object.fromEntries(
        (args?.ids ?? []).map((id) => [id, emptyPlanCounts]),
      );
    case "show_plan":
      return {
        plan: { id: args?.id ?? "", name: "Plan", archived: false },
        members: [],
        counts: emptyPlanCounts,
      };
    case "contextual_relationships":
      return {
        relationships: {
          parent: null,
          children: emptyPage,
          children_progress: { total: 0, done: 0 },
          prerequisites: emptyPage,
          blocking: emptyPage,
          related: emptyPage,
          discovered_while: emptyPage,
          discoveries: emptyPage,
          duplicate_of: null,
          duplicates: emptyPage,
        },
      };
    default:
      unknownCommands.push(command);
      throw new Error(`unexpected ${command}`);
  }
}

export function attachmentBrowseFixture(
  attachment: object,
  family: AttachmentFamily,
  details: { used_in?: number; legacy_drafts_pending?: boolean } = {},
) {
  return {
    attachment,
    family,
    home: null,
    used_in: 0,
    legacy_drafts_pending: false,
    pdf_pages: null,
    missing: false,
    opened: false,
    last_opened_at: null,
    ...details,
  };
}

type FileViewFixtureArgs = Record<string, unknown> & {
  id?: string;
  reference?: string;
  query?: { search: string };
  quarantined?: boolean;
};

/** Pack row and count fixtures into the navigator's single bridge response. */
export function mockFileViewReads(
  respond: (command: string, args?: FileViewFixtureArgs) => unknown,
  mock: {
    mockImplementation(
      reply: (command: string, args?: InvokeArgs) => Promise<unknown>,
    ): unknown;
  } = vi.mocked(invoke),
) {
  mock.mockImplementation(async (command, options) => {
    const response = await respond(
      command,
      options as FileViewFixtureArgs | undefined,
    );
    const offset = options && "offset" in options ? Number(options.offset) : 0;
    const limit = options && "limit" in options ? Number(options.limit) : 50;
    const page =
      command === "browse_attachments" && Array.isArray(response)
        ? {
            rows: response,
            next_offset: response.length === limit ? offset + limit : null,
          }
        : response;
    const recent =
      command === "attachment_stack_page" &&
      options &&
      "scope" in options &&
      options.scope === "recent";
    if (
      (command !== "current_work_attachments" &&
        !(offset === 0 && (recent || command === "browse_attachments"))) ||
      !page ||
      typeof page !== "object" ||
      "counts" in page
    ) {
      return page;
    }
    const countArgs = {
      quarantined: Boolean(
        options && "quarantined" in options && options.quarantined,
      ),
      ...(options &&
        "tagFilter" in options && { tagFilter: options.tagFilter }),
    };
    try {
      return {
        ...page,
        counts: { Ok: await respond("attachment_browse_counts", countArgs) },
      };
    } catch (Err) {
      return { ...page, counts: { Err } };
    }
  });
}

/** The native bridge omits IDs that are not registered in the fixture. */
export function registeredFileAvailability(
  args: unknown,
  ids: readonly string[],
) {
  const requested = (args as { ids?: string[] } | undefined)?.ids ?? [];
  const known = new Set(ids);
  return requested
    .filter((id) => known.has(id))
    .map((id) => ({
      id,
      state: "downloaded" as const,
      progress: null,
    }));
}
