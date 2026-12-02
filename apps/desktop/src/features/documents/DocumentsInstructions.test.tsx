// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { listTime } from "@/lib/format";
import { Documents } from "./Documents";
import type { DocumentRole } from "./api";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.resetAllMocks();
});

const updatedAt = "2026-11-26T15:00:00";
const document = (id: string, title: string, role: DocumentRole) => ({
  id,
  title,
  heading: title,
  body: "Document content.",
  created_at: updatedAt,
  updated_at: updatedAt,
  trashed: false,
  role,
});
const everyday = document("daily", "Everyday workflow", {
  kind: "workflow_guide",
});
const revised = document("revised", "Revised workflow", {
  kind: "workflow_guide",
});
const topic = document("topic", "Instructions for tickets", {
  kind: "instructions",
  topic: "tickets",
});
const items = [everyday, revised, topic];

function renderDocuments(scoped: (typeof projectTopic)[] = []) {
  const current = [
    ...items,
    ...scoped.filter((entry) => !entry.instruction_project.archived),
  ];
  const finished = scoped.filter((entry) => entry.instruction_project.archived);
  const available = [...current, ...finished];
  let activeGuideId: string | null = everyday.id;
  const trashed = new Set<string>();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const id = args && "id" in args ? args.id : undefined;
    const item = available.find((document) => document.id === id);
    switch (command) {
      case "current_work_documents":
        return {
          groups: [
            { plan: null, documents: [{ id: "notes", heading: "Open notes" }] },
          ],
          instructions: current
            .filter((entry) => !trashed.has(entry.id))
            .map((document) => ({
              ...document,
              active_workflow_guide: activeGuideId === document.id,
            })),
          finished: 1 + finished.length,
          unlinked: 1,
          trashed: 0,
        };
      case "finished_documents":
        return finished;
      case "workspace_instructions":
        return {
          active_guide_id: activeGuideId,
          guides: [everyday, revised],
          topics: [],
          trashed_guide: null,
        };
      case "stop_workflow_guide":
        if (activeGuideId === id) activeGuideId = null;
        return null;
      case "choose_workflow_guide":
        if (id !== null && item?.role.kind !== "workflow_guide")
          throw new Error("Expected a guide choice");
        activeGuideId = item?.id ?? null;
        return null;
      case "trash_workflow_guide": {
        if (!item) throw new Error("Expected a guide to trash");
        const wasActive = activeGuideId === item.id;
        if (wasActive) activeGuideId = null;
        trashed.add(item.id);
        return { was_active: wasActive, project_ids: [] };
      }
      case "undo_trash_workflow_guide":
        if (!item) throw new Error("Expected a guide to restore");
        trashed.delete(item.id);
        if (args && "wasActive" in args && args.wasActive)
          activeGuideId = item.id;
        return null;
      case "set_document_trashed":
        if (!item) throw new Error("Expected a Document");
        if (args && "trashed" in args && args.trashed) {
          trashed.add(item.id);
          if (activeGuideId === item.id) activeGuideId = null;
        } else trashed.delete(item.id);
        return { ...item, trashed: trashed.has(item.id) };
      case "show_document":
      case "open_document":
        return item && { ...item, trashed: trashed.has(item.id) };
      case "document_row":
        return (
          item && { ...item, active_workflow_guide: item.id === activeGuideId }
        );
      case "document_version":
        return [updatedAt, item ? trashed.has(item.id) : false];
      default:
        return bridgeDefault(command);
    }
  });
  return render(
    <TestReads>
      <StatusLineRegion>
        <Documents
          active
          capture={false}
          onCaptureClose={vi.fn()}
          currentTicket={null}
          onOpenTicket={vi.fn()}
          onOpenPlan={vi.fn()}
          target={null}
        />
      </StatusLineRegion>
    </TestReads>,
  );
}

const openMenu = () =>
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Document actions" }),
    {
      button: 0,
      ctrlKey: false,
    },
  );

it("lists Instructions after Open tickets and before the closed work groups", async () => {
  renderDocuments();
  const group = await screen.findByRole("button", {
    name: /^Instructions\s*3$/,
  });
  expect(group.getAttribute("aria-expanded")).toBe("true");
  expect(
    screen.getByRole("radio", { name: /^Current work\s*4$/ }),
  ).toBeTruthy();
  const list = within(screen.getByRole("region", { name: "Current work" }));
  expect(
    list
      .getAllByRole("button", {
        name: /^(Open|Instructions|Everyday|Revised|Finished|No Plan)/,
      })
      .map((button) => button.textContent),
  ).toEqual([
    "Open tickets 1",
    "Open notes",
    "Instructions 3",
    "Everyday workflow",
    "Revised workflow",
    "Instructions for tickets",
    "Finished work 1",
    "No Plan or ticket 1",
  ]);
  const everydayRow = list.getByRole("button", { name: everyday.title });
  const revisedRow = list.getByRole("button", { name: revised.title });
  await waitFor(() =>
    expect(everydayRow.closest("li")?.textContent).toContain(
      `${listTime(updatedAt)}·Active workflow guide`,
    ),
  );
  expect(revisedRow.closest("li")?.textContent).toContain(
    `${listTime(updatedAt)}·Workflow guide`,
  );
  expect(invoke).not.toHaveBeenCalledWith("workspace_instructions");
  fireEvent.click(group);
  expect(list.queryByRole("button", { name: everyday.title })).toBeNull();
  fireEvent.click(group);
  expect(list.getByRole("button", { name: everyday.title })).toBeTruthy();
});

it("chooses and stops using a guide from its normal Document reader", async () => {
  renderDocuments();
  fireEvent.click(await screen.findByRole("button", { name: revised.title }));
  await screen.findByRole("heading", { name: revised.title });
  expect(screen.getByText("Document content.")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Edit" })).toBeTruthy();
  openMenu();
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Use this guide" }),
  );
  expect(invoke).toHaveBeenCalledWith("choose_workflow_guide", {
    id: revised.id,
    requestId: expect.any(String),
  });
  await waitFor(() =>
    expect(screen.getAllByText("Active workflow guide")).toHaveLength(2),
  );

  openMenu();
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Stop using this guide" }),
  );
  expect(invoke).toHaveBeenCalledWith("stop_workflow_guide", {
    id: revised.id,
    requestId: expect.any(String),
  });
  await waitFor(() =>
    expect(screen.queryByText("Active workflow guide")).toBeNull(),
  );
});

it("undoes guide Trash from the reader and restores the guide in use", async () => {
  renderDocuments();
  fireEvent.click(await screen.findByRole("button", { name: everyday.title }));
  await waitFor(() =>
    expect(screen.getAllByText("Active workflow guide")).toHaveLength(2),
  );
  openMenu();
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Move to Trash" }),
  );

  expect(
    await screen.findByText(
      "Moved Everyday workflow to Trash",
      {},
      { timeout: 2000 },
    ),
  ).toBeTruthy();
  expect(screen.getByText("In Trash")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("trash_workflow_guide", {
    id: everyday.id,
    requestId: expect.any(String),
  });
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));

  expect(await screen.findByText("Restored Everyday workflow")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("undo_trash_workflow_guide", {
    id: everyday.id,
    wasActive: true,
    projectIds: [],
    requestId: expect.any(String),
  });
  await waitFor(() =>
    expect(screen.getAllByText("Active workflow guide")).toHaveLength(2),
  );
  expect(screen.queryByText("In Trash")).toBeNull();

  openMenu();
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Move to Trash" }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Restore" }));
  expect(invoke).toHaveBeenCalledWith("set_document_trashed", {
    id: everyday.id,
    trashed: false,
    requestId: expect.any(String),
  });
  await waitFor(() =>
    expect(screen.queryByText("Active workflow guide")).toBeNull(),
  );
});

it("shows the topic’s role in the reader and keeps its ordinary Document actions", async () => {
  renderDocuments();
  fireEvent.click(await screen.findByRole("button", { name: topic.title }));
  await screen.findByRole("heading", { name: topic.title });
  expect(screen.getByText("Read before ticket work")).toBeTruthy();
  openMenu();
  await screen.findByRole("menuitem", { name: "Export Markdown with files…" });
  expect(screen.queryByRole("menuitem", { name: "Use this guide" })).toBeNull();
});

const projectTopic = {
  ...topic,
  id: "billing-topic",
  project_id: "billing",
  instruction_mode: "append",
  instruction_project: { id: "billing", name: "Billing", archived: false },
};
const archivedTopic = {
  ...projectTopic,
  id: "legacy-topic",
  project_id: "legacy",
  instruction_mode: "replace",
  instruction_project: { id: "legacy", name: "Legacy API", archived: true },
};

it("labels Project topics and opens archived topics read-only in Finished work", async () => {
  renderDocuments([projectTopic, archivedTopic]);
  const instructions = await screen.findByRole("button", {
    name: /^Instructions\s*4$/,
  });
  const list = within(screen.getByRole("region", { name: "Current work" }));
  expect(list.getByText(/Billing.*Adds to Workspace/)).toBeTruthy();
  expect(list.queryByText(/Legacy API/)).toBeNull();
  expect(instructions.getAttribute("aria-expanded")).toBe("true");
  fireEvent.click(list.getByRole("button", { name: /^Finished work\s*2$/ }));
  const archived = await list.findByText(/Legacy API.*Replaces Workspace/);
  fireEvent.click(
    within(archived.closest("li")!).getByRole("button", {
      name: "Instructions for tickets",
    }),
  );
  expect(await screen.findByText(/Legacy API is archived/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
  openMenu();
  await screen.findByRole("menuitem", { name: "History…" });
  expect(screen.queryByRole("menuitem", { name: "Move to Trash" })).toBeNull();
});
