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
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { DocumentNavigation } from "@/features/documents/navigation";
import { TestReads } from "@/lib/workspace-reads/testing";
import { SettingsView } from "../SettingsView";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({
    value,
    onChange,
  }: {
    value: string;
    onChange: (value: string) => void;
  }) => (
    <textarea
      aria-label="Your thought"
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  ),
}));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const createdAt = "2026-11-28T15:00:00Z";
const updatedAt = "2026-11-28T15:01:00Z";
const filesStarter =
  "- Attach before and after screenshots for UI changes.\n- Name files after what they show.\n- Never attach secrets or customer data.";

function topicDocument(
  topic: "tickets" | "updates" | "files",
  body: string,
  trashed = false,
) {
  const title = `Instructions for ${topic}`;
  return {
    id: topic,
    title,
    heading: title,
    body,
    created_at: createdAt,
    updated_at: createdAt,
    trashed,
    role: { kind: "instructions", topic },
  };
}

const ticketInstructions = topicDocument(
  "tickets",
  "Titles say what is wrong or what to build, not how.",
);
const updateInstructions = topicDocument(
  "updates",
  "Post an update when you start.",
  true,
);
type TopicDocument = ReturnType<typeof topicDocument>;

function renderInstructions(...initial: TopicDocument[]) {
  const topics = new Map<string, TopicDocument>(
    initial.map((document) => [document.id, document]),
  );
  const openDocument = vi.fn();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const id = args && "id" in args ? String(args.id) : "";
    const document = topics.get(id);
    switch (command) {
      case "workspace_instructions":
        return {
          active_guide_id: null,
          guides: [],
          trashed_guide: null,
          topics: [...topics.values()].map((stored) => ({
            topic: stored.role.topic,
            document: stored,
            trashed: stored.trashed,
            first_line: stored.body.split("\n")[0]?.replace(/^- /, ""),
          })),
        };
      case "create_topic_instructions": {
        if (!args || !("topic" in args) || args.topic !== "files")
          throw new Error("Expected the files topic");
        const created = topicDocument("files", filesStarter);
        topics.set(created.id, created);
        return created;
      }
      case "show_document":
        return document;
      case "document_version":
        return [document?.updated_at, document?.trashed];
      case "save_document": {
        if (
          !document ||
          !args ||
          !("body" in args) ||
          typeof args.body !== "string"
        )
          throw new Error("Expected an existing topic and its body");
        const saved = { ...document, body: args.body, updated_at: updatedAt };
        topics.set(id, saved);
        return saved;
      }
      case "set_document_trashed": {
        if (
          !document ||
          !args ||
          !("trashed" in args) ||
          typeof args.trashed !== "boolean"
        )
          throw new Error("Expected a topic and the new Trash state");
        const saved = {
          ...document,
          trashed: args.trashed,
          updated_at: updatedAt,
        };
        topics.set(id, saved);
        return saved;
      }
      default:
        return [];
    }
  });
  render(
    <TestReads>
      <StatusLineRegion>
        <DocumentNavigation value={openDocument}>
          <SettingsView selected="instructions" onRestore={async () => {}} />
        </DocumentNavigation>
      </StatusLineRegion>
    </TestReads>,
  );
  return { openDocument };
}

test("shows all topics with their first line, reading timing, or Restore", async () => {
  renderInstructions(ticketInstructions, updateInstructions);
  const section = within(
    screen.getByRole("region", { name: "For specific work" }),
  );
  expect(
    section.getByText(
      "Agents read these right before that kind of work, so they always get the latest.",
    ),
  ).toBeTruthy();
  const rows = await section.findAllByRole("listitem");
  expect(rows.map((row) => row.textContent)).toEqual([
    "TicketsTitles say what is wrong or what to build, not how.",
    "UpdatesIn Trash.Restore",
    "DocumentsWhen agents write a DocumentAdd",
    "FilesWhen agents attach files to tickets or DocumentsAdd",
    "EvidenceWhen agents record branches, pull requests and checksAdd",
    "PlansWhen agents break work into a PlanAdd",
    "WhiteboardsWhen agents read or change WhiteboardsAdd",
    "TodayWhen agents help you plan your dayAdd",
  ]);
  expect(
    section.getByRole("button", { name: "Open instructions for tickets" }),
  ).toBeTruthy();
  expect(
    section.getByRole("button", { name: "Restore instructions for updates" }),
  ).toBeTruthy();
  expect(
    section.getByRole("button", { name: "Add instructions for files" }),
  ).toBeTruthy();
});

test("adds a fixed-title topic from its starter and reopens saved edits", async () => {
  renderInstructions();
  const add = await screen.findByRole("button", {
    name: "Add instructions for files",
  });
  add.focus();
  fireEvent.click(add);

  const dialog = within(
    await screen.findByRole("dialog", { name: "Instructions" }),
  );
  expect(invoke).toHaveBeenCalledWith("create_topic_instructions", {
    topic: "files",
    requestId: expect.any(String),
  });
  expect(
    dialog.getByRole("heading", { name: "Instructions for files" }),
  ).toBeTruthy();
  expect(dialog.queryByRole("textbox", { name: "Title" })).toBeNull();
  expect(
    dialog.getByText("Agents read these right before attaching files."),
  ).toBeTruthy();
  expect(dialog.getByText("Start writing. We’ll save as you go.")).toBeTruthy();
  const body = dialog.getByRole("textbox", { name: "Your thought" });
  expect(body).toHaveProperty("value", filesStarter);

  body.focus();
  fireEvent.change(body, {
    target: { value: "Include light and dark screenshots." },
  });
  fireEvent.keyDown(body, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(invoke).toHaveBeenCalledWith(
    "save_document",
    expect.objectContaining({
      id: "files",
      body: "Include light and dark screenshots.",
      titleChanged: false,
    }),
  );
  await screen.findByText("Include light and dark screenshots.");
  const open = screen.getByRole("button", {
    name: "Open instructions for files",
  });
  await waitFor(() => expect(document.activeElement).toBe(open));
  fireEvent.click(open);
  const reopened = within(
    await screen.findByRole("dialog", { name: "Instructions" }),
  );
  expect(
    reopened.getByRole("textbox", { name: "Your thought" }),
  ).toHaveProperty("value", "Include light and dark screenshots.");
});

async function openTopicMenu(topic: "tickets" | "updates") {
  fireEvent.click(
    await screen.findByRole("button", {
      name: `Open instructions for ${topic}`,
    }),
  );
  const dialog = within(
    await screen.findByRole("dialog", { name: "Instructions" }),
  );
  fireEvent.pointerDown(
    dialog.getByRole("button", { name: "Instructions actions" }),
    {
      button: 0,
      ctrlKey: false,
    },
  );
  return within(await screen.findByRole("menu"));
}

test("moves topic instructions to Trash and undoes it from the status line", async () => {
  renderInstructions(ticketInstructions);
  const menu = await openTopicMenu("tickets");
  expect(menu.getAllByRole("menuitem").map((item) => item.textContent)).toEqual(
    ["Open in Documents", "Move to Trash"],
  );
  fireEvent.click(menu.getByRole("menuitem", { name: "Move to Trash" }));
  await screen.findByText("Moved Instructions for tickets to Trash");
  expect(invoke).toHaveBeenCalledWith("set_document_trashed", {
    id: "tickets",
    trashed: true,
    requestId: expect.any(String),
  });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(
    screen.getByRole("button", { name: "Restore instructions for tickets" }),
  ).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await screen.findByText("Restored Instructions for tickets");
  expect(invoke).toHaveBeenCalledWith("set_document_trashed", {
    id: "tickets",
    trashed: false,
    requestId: expect.any(String),
  });
  expect(screen.getByText(ticketInstructions.body)).toBeTruthy();
});

test("restores a topic's existing Document from its row and opens it in Documents", async () => {
  const { openDocument } = renderInstructions(updateInstructions);
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Restore instructions for updates",
    }),
  );
  await screen.findByText("Restored Instructions for updates");
  expect(screen.getByText(updateInstructions.body)).toBeTruthy();

  const menu = await openTopicMenu("updates");
  fireEvent.click(menu.getByRole("menuitem", { name: "Open in Documents" }));
  await waitFor(() => expect(openDocument).toHaveBeenCalledWith("updates"));
  expect(screen.queryByRole("dialog")).toBeNull();
});
