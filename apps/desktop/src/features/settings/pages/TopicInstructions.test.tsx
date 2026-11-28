// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { SettingsView } from "../SettingsView";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const createdAt = "2026-11-28T15:00:00Z";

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
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "workspace_instructions")
      return {
        active_guide_id: null,
        guides: [],
        trashed_guide: null,
        topics: initial.map((document) => ({
          topic: document.role.topic,
          document,
          trashed: document.trashed,
          first_line: document.body.split("\n")[0],
        })),
      };
    return [];
  });
  return render(
    <TestReads>
      <StatusLineRegion>
        <SettingsView selected="instructions" onRestore={async () => {}} />
      </StatusLineRegion>
    </TestReads>,
  );
}

test("shows six topics with their first line, reading timing, or Restore", async () => {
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
