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

function renderDocuments() {
  let activeGuideId: string | null = everyday.id;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const id = args && "id" in args ? args.id : undefined;
    const item = items.find((document) => document.id === id);
    switch (command) {
      case "current_work_documents":
        return {
          groups: [
            { plan: null, documents: [{ id: "notes", heading: "Open notes" }] },
          ],
          instructions: items.map((document) => ({
            ...document,
            active_workflow_guide: activeGuideId === document.id,
          })),
          finished: 1,
          unlinked: 1,
          trashed: 0,
        };
      case "workspace_instructions":
        return {
          active_guide_id: activeGuideId,
          guides: [everyday, revised],
          topics: [],
          trashed_guide: null,
        };
      case "choose_workflow_guide":
        if (id !== null && item?.role.kind !== "workflow_guide")
          throw new Error("Expected a guide choice");
        activeGuideId = item?.id ?? null;
        return null;
      case "open_document":
        return item;
      case "document_row":
        return (
          item && { ...item, active_workflow_guide: item.id === activeGuideId }
        );
      case "document_version":
        return [updatedAt, false];
      default:
        return bridgeDefault(command);
    }
  });
  return render(
    <TestReads>
      <Documents
        active
        capture={false}
        onCaptureClose={vi.fn()}
        currentTicket={null}
        onOpenTicket={vi.fn()}
        onOpenPlan={vi.fn()}
        target={null}
      />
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
  expect(invoke).toHaveBeenCalledWith("choose_workflow_guide", {
    id: null,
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
