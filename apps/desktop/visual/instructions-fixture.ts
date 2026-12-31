import { compactFixture } from "@/test/ticket-row-fixtures";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type {
  Document,
  DocumentRole,
  DocumentSummary,
  InstructionTopic,
} from "@/features/documents/api";
import { instructionTopicSchema } from "@/features/documents/api";
import type {
  ChatWorkflowGuideScope,
  ProjectInstructions,
  ProjectWorkflowGuideChoice,
  WorkspaceInstructions,
} from "@/features/instructions/api";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { planFlowFixture, planWorkFixture } from "@/test/plan-work-fixture";

declare global {
  interface Window {
    instructionsFixture: {
      empty: boolean;
      projects: boolean;
      plan: boolean;
      chatFile?: boolean;
      customCaption?: boolean;
    };
    unknownCommands: string[];
  }
}

const today = "2026-11-28T15:00:00Z";
const yesterday = "2026-11-27T15:00:00Z";
const guideRole = { kind: "workflow_guide" } as const;

type SeedDocument = Document & DocumentSummary;

function document(
  id: string,
  title: string,
  body: string,
  role?: DocumentRole,
  updatedAt = today,
): SeedDocument {
  return {
    id,
    title,
    heading: title,
    body,
    created_at: updatedAt,
    updated_at: updatedAt,
    trashed: false,
    opened: true,
    ...(role && { role }),
  };
}

const everyday = document(
  "everyday",
  "Everyday workflow",
  [
    "## Ticket types",
    "- **Bug:** something that worked and now doesn't. The title says what is wrong, not the fix.\n- **Feature:** new behaviour someone asked for. Link the Document that describes it.\n- **Chore:** upkeep with no visible change, such as dependency bumps.",
    "## Tags",
    "- One area tag on every ticket: `area:auth`, `area:billing`, or `area:web`.\n- `needs-design` when the UI isn't decided yet. Don't start those.",
    "## Workflows by type",
    "### Bug",
    "1. Reproduce it first and write the steps in an Activity.\n2. Add a failing test, then fix.\n3. Move to **In review** with the test name as evidence.",
    "### Feature",
    "1. Read the linked Document. Ask in an Activity if something is unclear.\n2. Work on a branch named after the ticket, such as `lm-42-export`.\n3. Move to **In review** with the pull request as evidence.",
  ].join("\n\n"),
  guideRole,
);
const revised = document(
  "revised",
  "Revised workflow",
  everyday.body,
  guideRole,
  yesterday,
);
const guideStarter = document(
  "guide-starter",
  "Untitled guide",
  [
    "## Ticket types",
    "- **Bug**: something that worked and now doesn't.\n- **Feature**: new behaviour someone asked for.",
    "## Tags",
    "- Tags in this Workspace: `area:auth`, `area:billing`, `area:web`, `needs-design`.",
    "## Workflows by type",
    "### Bug",
    "1. Reproduce it, then fix it with a test.",
    "### Feature",
    "1. Read the linked Document before you start.",
    "## Reporting to ticketd",
    "- Set **In progress** when you start and **In review** when you hand off.",
  ].join("\n\n"),
  guideRole,
);
function topic(topic: InstructionTopic, body: string, updatedAt = today) {
  return document(
    topic,
    "Instructions for " + topic,
    body,
    { kind: "instructions", topic },
    updatedAt,
  );
}
const tickets = topic(
  "tickets",
  "- Titles say what is wrong or what to build, not how.",
  "2026-11-28T14:10:00Z",
);
const updates = topic(
  "updates",
  "- Post one when you start, find the cause, change direction, get stuck or hand off.",
  yesterday,
);
const files = topic(
  "files",
  "- Attach before and after screenshots for UI changes.\n- Name files after what they show.\n- Never attach secrets or customer data.",
);
const openWork = {
  ...document("csv", "CSV export: what to include", "Include all columns."),
  tickets: [
    { reference: "T-LM42", title: "Export", status: "In progress", open: true },
  ],
};
const unlinked = document(
  "release",
  "Release checklist",
  "Check the release notes.",
  undefined,
  yesterday,
);

const billing = {
  id: "billing",
  name: "Billing",
  archived: false,
  path: "/repos/billing",
  paths: ["/repos/billing"],
};
const legacy = {
  id: "legacy",
  name: "Legacy API",
  archived: true,
  path: "/repos/legacy",
  paths: ["/repos/legacy"],
};
const projectTopics: SeedDocument[] = [
  {
    ...topic("tickets", "Link the public issue URL before starting."),
    id: "billing-tickets",
    project_id: billing.id,
    instruction_project: billing,
    instruction_mode: "append",
  },
  {
    ...topic("evidence", "Attach screenshots of both themes."),
    id: "billing-evidence",
    project_id: billing.id,
    instruction_project: billing,
    instruction_mode: "replace",
  },
  {
    ...topic("tickets", "Reference the v1 deprecation checklist."),
    id: "legacy-tickets",
    project_id: legacy.id,
    instruction_project: legacy,
    instruction_mode: "replace",
  },
];
const conflictSummary = {
  kind: "document",
  id: "billing-tickets",
  reference: null,
  title: "Instructions for tickets · Billing",
  fields: ["instruction_mode", "body"],
  detected_at: today,
  read: false,
};

const {
  empty,
  projects: withProjects,
  plan: seededPlan,
  chatFile,
} = window.instructionsFixture;

const chatTitle = "The session expires while I'm typing a long comment";
// A ticket the second Chat links, which the header scenarios (T-AX216, T-AX215)
// open beside it. It matches the first of the Plan's tickets below.
const linked = {
  kind: "ticket" as const,
  id: "ticket-1",
  reference: "T-HL1",
  title: "First",
  status: "Todo",
};
export const chatClient = createMockChatClient({
  now: today,
  records: withProjects
    ? [{ kind: "project", id: billing.id, title: billing.name }]
    : [linked],
  chats: [
    {
      chat: chatState({
        id: "sample",
        title: chatTitle,
        harness: { id: "claude-code", name: "Claude Code" },
        folder: { path: "/workspace/scratch/sample", name: "Scratch folder" },
        context: {
          used: 164_000,
          window: 200_000,
          categories: [],
          at: Date.parse(today),
        },
        workflow_guide: {
          document_id: everyday.id,
          title: everyday.heading,
          changed: false,
          available: true,
        },
      }),
      items: [
        {
          id: "sample-input",
          at: today,
          kind: "user",
          text: chatTitle + ". Fix it.",
          delivery: "delivered",
        },
        {
          id: "sample-reply",
          at: today,
          kind: "response",
          text: "Reproduced it first: the session ended after 30 minutes even while you typed. Added a failing test, then kept the session alive while you type. The test passes.",
          state: "complete",
        },
      ],
    },
    {
      chat: chatState({
        id: "linked",
        title: "Discuss the first ticket",
        harness: { id: "claude-code", name: "Claude Code" },
        links: [linked],
      }),
    },
  ],
});

const receiptFile = {
  id: "receipt-file",
  display_name: "Confirmation.md",
  original_filename: "Confirmation.md",
  size_bytes: 128,
  kind: "local_snapshot",
  locator: "receipt-file/Confirmation.md",
};
const receiptText = "Receipt 1042\nPayment confirmed once after retry.";
const savedReplies: SeedDocument[] = [];
if (chatFile) {
  const replies: Partial<Record<number, string>> = {
    11: "Scenario 11 passed. The receipt identifier survived a retry.",
    12: "The receipt confirms one payment after the retry. [Confirmation.md](ticketd://attachment/workspace/receipt-file)",
  };
  const createChat = chatClient.createChat;
  chatClient.createChat = async (input) => {
    const result = await createChat(input);
    const id = result.chat_id;
    for (let number = 1; number <= 12; number += 1) {
      chatClient.push(id, {
        id: `check-${number}`,
        at: today,
        turn_id: `review-${number}`,
        kind: "user",
        text: `Review payment scenario ${number} against the retry checklist.`,
        delivery: "delivered",
      });
      chatClient.push(id, {
        id: `reply-${number}`,
        at: today,
        turn_id: `review-${number}`,
        kind: "response",
        text:
          replies[number] ??
          `Scenario ${number} passed. The customer sees one confirmation and the earlier attempt remains visible in the audit history.`,
        state: "complete",
      });
    }
    chatClient.patch(id, { activity: "idle", turn_running: null, doing: null });
    return result;
  };
  const saveAsDocument = chatClient.saveAsDocument;
  chatClient.saveAsDocument = async (id, itemId, title, selection) => {
    const savedId = await saveAsDocument(id, itemId, title, selection);
    if (selection.kind === "response") {
      savedReplies.push(document(savedId, title, selection.text));
    }
    return savedId;
  };
}

// The header scenarios (T-AX216) need a Plan with tickets; the Instructions
// scenarios do not seed one, so their lists stay empty.
const plan = { id: "P-lanes", name: "Header lanes", archived: false };
const planCounts = {
  todo: 3,
  in_progress: 0,
  in_review: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
  total: 3,
};
const planTickets = ["First", "Second", "Third"].map((title, index) => ({
  id: "ticket-" + (index + 1),
  local_number: index + 1,
  reference: "T-HL" + (index + 1),
  title,
  body: "",
  status: "Todo",
  status_history_number: 1,
  trashed: false,
  updated_at: today,
  latest_update: null,
  tags: [] as string[],
  plan_id: plan.id,
  project_id: null,
  availability: "Ready",
  prerequisites: [],
  duplicate_of: null,
  duplicates: [],
  duplicate_redirect: null,
  source: null,
  publication: null,
  parent: null,
  children: [],
}));
const guides = empty ? [] : [everyday, revised];
const topics = empty ? [] : [tickets, updates];
let activeGuide: string | null = empty ? null : everyday.id;
let trashedGuide: SeedDocument | null = null;
let trashedProjectGuide: SeedDocument | null = null;
let revision = 0;
let projectChoice: ProjectWorkflowGuideChoice = {
  mode: "guide",
  guide_id: revised.id,
};
function scopes(project: typeof billing): ProjectInstructions {
  const choice = (
    project.archived ? { mode: "guide", guide_id: revised.id } : projectChoice
  ) as ProjectWorkflowGuideChoice;
  const guideId = choice.mode === "guide" ? choice.guide_id : null;
  const effective = choice.mode === "inherit" ? activeGuide : guideId;
  return {
    project_id: project.id,
    project_name: project.name,
    archived: project.archived,
    guide_mode: choice.mode,
    guide_id: guideId,
    trashed_guide: project.archived ? null : trashedProjectGuide,
    effective_guide:
      guides.find((guide) => guide.id === effective && !guide.trashed) ?? null,
    topics: instructionTopicSchema.options.map((key) => {
      const workspace = topics.find(
        (entry) =>
          entry.role?.kind === "instructions" &&
          entry.role.topic === key &&
          !entry.trashed,
      );
      const entry = projectTopics.find(
        (entry) =>
          entry.project_id === project.id &&
          entry.role?.kind === "instructions" &&
          entry.role.topic === key,
      );
      return {
        topic: key,
        document: entry ?? null,
        instruction_mode: entry?.instruction_mode ?? null,
        trashed: entry?.trashed ?? false,
        first_line: entry?.body ?? "",
        workspace_has_instructions: !!workspace,
        ...(workspace && {
          workspace_first_line: workspace.body
            .replace(/^- /, "")
            .split("\n")[0],
        }),
      };
    }),
  };
}

function chooseGuide(id: string | null) {
  activeGuide = id;
  trashedGuide = null;
}

function find(id: string | undefined) {
  const found = [
    ...guides,
    ...topics,
    ...projectTopics,
    ...savedReplies,
    openWork,
    unlinked,
  ].find((entry) => entry.id === id);
  if (!found) throw Error("Unknown fixture Document " + id);
  return found;
}

function fallback(command: string, args: { id?: string | null }) {
  return bridgeDefault(command, { ...(args.id && { id: args.id }) });
}

mockWindows("main");
mockIPC(
  (command, payload) => {
    const args = (payload ?? {}) as {
      id?: string | null;
      projectId?: string;
      includeArchived?: boolean;
      choice?: ProjectWorkflowGuideChoice;
      mode?: "append" | "replace";
      topic?: InstructionTopic;
      projection?: string;
      reference?: string;
      trashed?: boolean;
      wasActive?: boolean;
      projectIds?: string[];
    };
    switch (command) {
      case "resolve_attachment_uri":
        if (chatFile) return receiptFile;
        return fallback(command, args);
      case "attachment_availability":
        if (chatFile) {
          return [{ id: receiptFile.id, state: "downloaded", progress: null }];
        }
        return fallback(command, args);
      case "attachment_preview":
        if (chatFile) {
          return {
            attachment: receiptFile,
            status: "unsupported",
            media_type: null,
            message: null,
            can_open: true,
            text_excerpt: { text: receiptText, truncated: false },
            text: {
              total_bytes: receiptText.length,
              shown_bytes: receiptText.length,
              partial: false,
            },
            usage: { total: 0, entries: [], legacy_drafts_pending: false },
          };
        }
        return fallback(command, args);
      case "attachment_text":
        if (chatFile) return Array.from(new TextEncoder().encode(receiptText));
        return fallback(command, args);
      case "list_projects":
        return withProjects ? [billing, legacy] : [];
      case "project_instructions_summaries":
        return (
          withProjects
            ? [billing, ...(args.includeArchived ? [legacy] : [])]
            : []
        ).map((project) => {
          const scoped = scopes(project);
          return {
            project_id: project.id,
            project_name: project.name,
            archived: project.archived,
            guide_mode: scoped.guide_mode,
            guide_id: scoped.guide_id,
            guide_title:
              scoped.guide_mode === "guide"
                ? (scoped.effective_guide?.heading ?? null)
                : null,
            has_trashed_guide: Boolean(scoped.trashed_guide),
            topic_count: scoped.topics.filter(
              ({ document, trashed }) => document && !trashed,
            ).length,
            trashed_topic_count: scoped.topics.filter(({ trashed }) => trashed)
              .length,
          };
        });
      case "project_instructions":
        return scopes(args.projectId === legacy.id ? legacy : billing);
      case "choose_project_workflow_guide":
        if (args.choice) {
          projectChoice = args.choice;
          trashedProjectGuide = null;
        }
        revision++;
        return null;
      case "create_project_topic_instructions": {
        if (!args.topic) throw Error("Expected a Project topic");
        const entry = {
          ...topic(args.topic, ""),
          id: `billing-${args.topic}`,
          project_id: billing.id,
          instruction_project: billing,
          instruction_mode: "append" as const,
        };
        projectTopics.push(entry);
        revision++;
        return entry;
      }
      case "set_project_topic_mode": {
        const entry = find(`billing-${args.topic}`);
        entry.instruction_mode = args.mode ?? "append";
        revision++;
        return entry;
      }
      case "preview_chat_workflow_guide": {
        const { links } = payload as ChatWorkflowGuideScope;
        const scoped =
          withProjects &&
          links.some(({ kind, id }) => kind === "project" && id === billing.id);
        const choice: ProjectWorkflowGuideChoice = scoped
          ? projectChoice
          : { mode: "inherit" };
        const effective = guides.find(
          (guide) =>
            !guide.trashed &&
            guide.id ===
              (choice.mode === "guide"
                ? choice.guide_id
                : choice.mode === "none"
                  ? null
                  : activeGuide),
        );
        return {
          guide: effective
            ? { id: effective.id, title: effective.heading }
            : null,
          source:
            choice.mode === "inherit"
              ? { kind: "workspace" }
              : {
                  kind: choice.mode === "none" ? "project_none" : "project",
                  project_id: billing.id,
                  project_name: billing.name,
                },
          project: scoped
            ? {
                id: billing.id,
                name: billing.name,
                matched_by: "linked_project",
              }
            : null,
          workspace_guide_title:
            guides.find(({ id, trashed }) => id === activeGuide && !trashed)
              ?.heading ?? null,
        };
      }
      case "sync_conflicts":
        return withProjects ? [conflictSummary] : [];
      case "sync_conflict":
        return {
          ...conflictSummary,
          local_device: "Laptop",
          fields: [
            {
              field: "instruction_mode",
              local: "Add to Workspace",
              remote: "Replace Workspace",
            },
            {
              field: "body",
              local: "Link the public issue URL.",
              remote: "Confirm the scope in the Plan.",
            },
          ].map((field) => ({
            ...field,
            section: null,
            remote_device: "Studio",
            detected_at: today,
            local_changed_at: today,
            remote_changed_at: yesterday,
          })),
        };
      case "list_plans":
        return seededPlan ? [plan] : fallback(command, args);
      case "active_plan_counts":
        return seededPlan ? { [plan.id]: planCounts } : fallback(command, args);
      case "find_tickets":
        return seededPlan ? planTickets : [];
      case "show_ticket":
        return (
          planTickets.find((ticket) => ticket.reference === args.reference) ??
          fallback(command, args)
        );
      case "show_plan":
        return seededPlan
          ? {
              plan,
              counts: planCounts,
              members: planTickets,
              documents: [],
              // The Overview lists the tickets by what they need.
              work: planWorkFixture(planTickets),
            }
          : fallback(command, args);
      case "plan_flow":
        // One ticket per lane, so all three lanes share the pane beside a ticket.
        return seededPlan
          ? planFlowFixture(
              planTickets,
              [["T-HL1"], ["T-HL2"], ["T-HL3"]],
              [
                { blocker: "T-HL1", dependent: "T-HL2" },
                { blocker: "T-HL2", dependent: "T-HL3" },
              ],
            )
          : fallback(command, args);
      case "workspace_instructions":
        return {
          active_guide_id: activeGuide,
          guides: guides.filter((guide) => !guide.trashed),
          trashed_guide: trashedGuide,
          topics: topics.flatMap((entry) =>
            entry.role?.kind === "instructions"
              ? [
                  {
                    topic: entry.role.topic,
                    document: entry,
                    trashed: entry.trashed,
                    first_line:
                      entry.body.replace(/^- /, "").split("\n")[0] ?? "",
                  },
                ]
              : [],
          ),
        } satisfies WorkspaceInstructions;
      case "show_document":
      case "open_document":
        return find(args.id ?? undefined);
      case "document_row": {
        const entry = find(args.id ?? undefined);
        return { ...entry, active_workflow_guide: entry.id === activeGuide };
      }
      case "document_version": {
        const entry = find(args.id ?? undefined);
        return [entry.updated_at, entry.trashed];
      }
      case "current_work_documents":
        return {
          groups: [{ plan: null, documents: [openWork] }],
          instructions: [
            ...guides,
            ...topics,
            ...(withProjects
              ? projectTopics.filter(
                  ({ instruction_project }) => !instruction_project?.archived,
                )
              : []),
          ]
            .filter((entry) => !entry.trashed)
            .map((entry) => ({
              ...entry,
              active_workflow_guide: entry.id === activeGuide,
            })),
          finished: withProjects ? 1 : 0,
          unlinked: 1,
          trashed: [...guides, ...topics].filter((entry) => entry.trashed)
            .length,
        };
      case "finished_documents":
        return withProjects
          ? projectTopics.filter(
              ({ instruction_project }) => instruction_project?.archived,
            )
          : [];
      case "unlinked_documents":
        return [unlinked];
      case "stop_workflow_guide":
        if (activeGuide === args.id) activeGuide = null;
        revision++;
        return null;
      case "choose_workflow_guide":
        chooseGuide(args.id ?? null);
        revision++;
        return null;
      case "create_workflow_guide": {
        const guide = {
          ...guideStarter,
          id: `${guideStarter.id}-${guides.length}`,
        };
        if (!guides.some((existing) => !existing.trashed))
          chooseGuide(guide.id);
        guides.push(guide);
        revision++;
        return guide;
      }
      case "create_topic_instructions":
        if (args.topic !== "files")
          throw Error("Unknown fixture topic " + args.topic);
        topics.push(files);
        revision++;
        return files;
      case "trash_workflow_guide": {
        const guide = find(args.id ?? undefined);
        guide.trashed = true;
        revision++;
        const wasActive = activeGuide === guide.id;
        if (wasActive) {
          activeGuide = null;
          trashedGuide = guide;
        }
        const chosenHere =
          withProjects &&
          projectChoice.mode === "guide" &&
          projectChoice.guide_id === guide.id;
        if (chosenHere) {
          projectChoice = { mode: "none" };
          trashedProjectGuide = guide;
        }
        return {
          was_active: wasActive,
          project_ids: chosenHere ? [billing.id] : [],
        };
      }
      case "undo_trash_workflow_guide": {
        const guide = find(args.id ?? undefined);
        guide.trashed = false;
        if (args.wasActive) chooseGuide(guide.id);
        if (args.projectIds?.includes(billing.id)) {
          projectChoice = { mode: "guide", guide_id: guide.id };
          trashedProjectGuide = null;
        }
        revision++;
        return null;
      }
      case "set_document_trashed": {
        const entry = find(args.id ?? undefined);
        entry.trashed = args.trashed === true;
        if (!entry.trashed && entry.id === trashedGuide?.id)
          trashedGuide = null;
        if (!entry.trashed && entry.id === trashedProjectGuide?.id)
          trashedProjectGuide = null;
        revision++;
        return entry;
      }
      case "take_plugin_folder_request":
        return null;
      case "workspace_change_token":
        return revision;
      case "draft_cutover_pending":
        return false;
      case "draft_retentions":
      case "document_tags":
      case "agent_list":
      case "agent_chats":
      case "agent_work":
        return [];
      case "find_ticket_rows":
        return seededPlan
          ? planTickets.map((ticket) => compactFixture(ticket))
          : [];
      case "find_tickets_with_updates":
        if (args.projection)
          return { items: seededPlan ? planTickets : [], omitted: false };
        return seededPlan
          ? planTickets.map((ticket) => ({ ticket, latest_update: null }))
          : [];
      case "plugin:window|inner_size":
        return {
          width: window.innerWidth * window.devicePixelRatio,
          height: window.innerHeight * window.devicePixelRatio,
        };
      case "plugin:window|scale_factor":
        return window.devicePixelRatio;
      case "plugin:window|is_decorated":
        return !window.instructionsFixture.customCaption;
      case "plugin:window|is_maximized":
      case "plugin:window|is_fullscreen":
        return false;
      case "plugin:notification|register_listener":
      case "plugin:notification|registerListener":
        return 1;
      case "plugin:window|set_title":
      case "plugin:window|set_background_color":
      case "plugin:window|set_theme":
      case "plugin:webview|set_webview_background_color":
      case "report_webview_error":
        return null;
      case "check_cli":
        return {
          found: true,
          on_path: true,
          path: "/bin/ticketd",
          version: "0.2.0",
          version_matches: true,
          workspace_path: "/workspace",
          workspace_matches: true,
          app_version: "0.2.0",
          app_workspace_path: "/workspace",
          suggested_directory: null,
        };
      case "updates_state":
        return {
          revision: 0,
          automatic: false,
          dismissed: false,
          install_on_quit: false,
          status: "unavailable",
        };
      default:
        return fallback(command, args);
    }
  },
  { shouldMockEvents: true },
);

window.unknownCommands = unknownCommands;
