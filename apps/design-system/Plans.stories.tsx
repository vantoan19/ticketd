import type { FindFilter } from "@/lib/api/client";
import { withTicketRowFixtures } from "@/test/ticket-row-fixtures";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { useEffect, useLayoutEffect, useRef } from "react";
import { TicketWorkspaceView } from "@/features/tickets/TicketWorkspaceView";
import { ticketFor } from "@/features/tickets/open-ticket/parts/ticket-fixture";
import { useTicketWorkspace } from "@/features/tickets/useTicketWorkspace";
import { useBulkEdit } from "@/features/tickets/useBulkEdit";
import { TestReads } from "@/lib/workspace-reads/testing";
import { installWidthQueries } from "@/lib/width-queries";
import { bridgeDefault } from "@/test/bridge-defaults";
import { planWorkFixture } from "@/test/plan-work-fixture";
import {
  planFeedFixture,
  planRecordBridge,
  planRecordFixture,
  planUpdateFixture,
} from "@/test/plan-record-fixture";

const plan = {
  id: "plan-1",
  name: "Desktop release",
  purpose: "Verify keyboard access and publish the release guide.",
  archived: false,
};
const members = [
  ticketFor("T-DS21", {
    title: "Review keyboard access",
    body: "Check the return shortcut in the narrow reader.",
    status: "In review",
  }),
  ticketFor("T-DS22", {
    title: "Verify the upgrade path",
    body: "Review the migration steps on a clean profile.",
    status: "In progress",
  }),
  ticketFor("T-DS23", {
    title: "Publish the guide",
    body: "Include the changes to list navigation.",
    availability: "Ready",
  }),
  ticketFor("T-DS24", {
    title: "Prepare sample data",
    body: "Use disposable records for this review.",
    status: "Done",
  }),
].map((ticket) => ({
  ...ticket,
  plan_id: plan.id,
  updated_at: "2026-12-01T09:00:00Z",
}));
const counts = {
  total: 4,
  todo: 1,
  in_progress: 1,
  in_review: 1,
  done: 1,
  canceled: 0,
  duplicate: 0,
};

function installPlan() {
  const update = planUpdateFixture({
    plan_id: plan.id,
    brief: "Release review scheduled.",
  });
  const record = planRecordFixture({
    plan_id: plan.id,
    update_count: 1,
    latest_update: {
      activity_id: update.id,
      brief: { text: update.brief, truncated: false },
      reported_at: update.reported_at,
      updated_at: update.updated_at,
      editing_agent: null,
      supporting_document_id: null,
    },
  });
  const answerRecord = planRecordBridge({
    record,
    feed: planFeedFixture([update]),
  });
  const [review] = members;
  mockWindows("main");
  mockIPC(
    withTicketRowFixtures((command, payload) => {
      const { reference, projection, filter } = (payload ?? {}) as {
        filter?: FindFilter;
        reference?: string;
        projection?: string;
      };
      const answer = answerRecord(command, payload);
      if (answer !== undefined) return answer;
      switch (command) {
        case "list_plans":
          return [plan];
        case "show_plan":
          return {
            plan,
            members,
            counts,
            documents: [],
            work: planWorkFixture(members),
          };
        case "mark_plan_updates_read":
          return null;
        case "plan_dependency_graph":
          return {
            nodes: members.map((ticket) => ({ ...ticket, boundary: false })),
            edges: [],
            max_nodes: 50,
            max_depth: 1,
            max_edges: 300,
            max_work: 3000,
            omitted_neighbors: false,
            omitted_edges: false,
            truncated: false,
          };
        case "plan_files":
          return [
            {
              reference: review!.reference,
              title: review!.title,
              status: review!.status,
              files: [
                {
                  id: "checklist",
                  display_name: "Keyboard checklist",
                  original_filename: "keyboard.txt",
                  size_bytes: 128,
                  kind: "local_snapshot",
                  locator: "files/keyboard.txt",
                },
              ],
            },
          ];
        case "show_ticket":
          return members.find((ticket) => ticket.reference === reference);
        case "count_tickets":
          return counts;
        case "find_tickets_with_updates": {
          const matches = members.filter(
            (ticket) => !filter?.status || ticket.status === filter.status,
          );
          const page = filter
            ? matches.slice(filter.offset, filter.offset + filter.limit)
            : matches;
          return projection
            ? { items: page, omitted: false }
            : page.map((ticket) => ({ ticket, latest_update: null }));
        }
        default:
          return bridgeDefault(command, reference ? { reference } : {});
      }
    }),
  );
  const stop = installWidthQueries(document.body);
  return () => {
    stop();
    clearMocks();
  };
}

function PlanWorkspace() {
  const workspace = useTicketWorkspace(
    () => {},
    () => {},
  );
  const bulk = useBulkEdit(() => workspace.refresh());
  const started = useRef(false);
  useEffect(() => {
    if (started.current || !workspace.plans.length) return;
    started.current = true;
    workspace.scope("all", "all", plan.id);
    workspace.setPlanView("overview");
  }, [workspace]);
  return (
    <TicketWorkspaceView
      workspace={workspace}
      bulk={bulk}
      hidden={false}
      inboxTarget={null}
      onCreate={() => {}}
    />
  );
}

function ReleasePlan() {
  useLayoutEffect(installPlan, []);
  return (
    <TestReads>
      <div className="flex h-dvh flex-col bg-surface">
        <PlanWorkspace />
      </div>
    </TestReads>
  );
}

const meta = {
  title: "Product Examples/Plans",
  component: ReleasePlan,
  tags: ["autodocs"],
  parameters: {
    layout: "fullscreen",
    docs: {
      story: { inline: false, height: "560px" },
      description: {
        component: [
          "Review the Desktop release Plan. Its latest update belongs to the Plan record. The Keyboard checklist belongs to a member ticket and appears in Ticket files.",
          "Choose Review keyboard access to open the ticket beside the navigator. Press Escape to return to the overview. Below 800px of panel width, use Plan and Tickets to move between the same two panes. In the desktop shell, the Details column needs 920px of work area. Below that threshold, use the header to open Details for the same Plan.",
          "Choose Manage dependencies from Plan actions to inspect the Plan's dependencies. Back to Desktop release restores focus to Plan actions.",
          "[Overview source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/plans/PlanOverview.tsx) · [Plan record](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/plans/record/PlanRecordColumn.tsx) · [Tickets rail](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/plans/PlanTicketsRail.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof ReleasePlan>;
export default meta;
export const Overview: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-plans",
    "intent-plan-overview",
    "intent-plan-record",
    "intent-plan-members",
    "intent-select-ticket",
  ],
};
