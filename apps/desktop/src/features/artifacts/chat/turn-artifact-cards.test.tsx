// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ArtifactTabOpener } from "./artifact-open";
import { TurnArtifactCards } from "./TurnArtifactCards";

afterEach(() => {
  cleanup();
  clearMocks();
});

const save = (turn: string, number: number, at: string) => ({
  turn_id: turn,
  saved_at: at,
  card: {
    artifact_id: "art-1",
    version_id: `v${number}`,
    title: "Checkout flow",
    artifact_type: "design",
    number,
    // A newer version is current; the card stays on its own.
    current_version_id: "v9",
    released: false,
    incomplete: false,
    primary: "index.html",
    primary_filename: "index.html",
    thumbnail: null,
  },
});

function show(response?: string, after?: string) {
  mockIPC((command) => {
    if (command === "chat_artifacts")
      return [
        save("turn-1", 1, "2026-12-01T10:00:00Z"),
        save("turn-1", 2, "2026-12-01T12:00:00Z"),
        save("turn-2", 3, "2026-12-01T13:00:00Z"),
      ];
    if (command === "artifact_versions") return [];
    return undefined;
  });
  const open = vi.fn();
  render(
    <TestReads>
      <ArtifactTabOpener.Provider value={open}>
        <TurnArtifactCards
          chatId="chat-1"
          saves={{ turnId: "turn-1", ...(after && { after }) }}
          response={response}
        />
      </ArtifactTabOpener.Provider>
    </TestReads>,
  );
  return open;
}

const names = () =>
  screen.getAllByRole("button").map((each) => each.getAttribute("aria-label"));

test("a turn shows one card per version it saved, pinned to that version", async () => {
  const open = show();
  await screen.findAllByRole("button");
  expect(names()).toEqual([
    "Open Checkout flow, Design · v2",
    "Open Checkout flow, Design · v1",
  ]);
  await userEvent.click(screen.getAllByRole("button")[0]!);
  expect(open).toHaveBeenCalledWith({
    id: "art-1",
    version: "v2",
    title: "Checkout flow",
  });
  await userEvent.click(screen.getAllByRole("button")[1]!);
  expect(open).toHaveBeenCalledWith({
    id: "art-1",
    version: "v1",
    title: "Checkout flow",
  });
});

test("a version the response pins alone has no second card", async () => {
  show("Done.\n\n[Checkout](ticketd://artifact/ws/art-1~v2)\n");
  await screen.findAllByRole("button");
  expect(names()).toEqual(["Open Checkout flow, Design · v1"]);
});

test("after a steer only the later saves show", async () => {
  show(undefined, "2026-12-01T11:00:00Z");
  await screen.findAllByRole("button");
  expect(names()).toEqual(["Open Checkout flow, Design · v2"]);
});

test("the card of the newest version opens the Design that follows the next one", async () => {
  const newest = save("turn-1", 2, "2026-12-01T12:00:00Z");
  newest.card.current_version_id = newest.card.version_id;
  mockIPC((command) => {
    if (command === "chat_artifacts") return [newest];
    if (command === "artifact_versions") return [];
    return undefined;
  });
  const open = vi.fn();
  render(
    <TestReads>
      <ArtifactTabOpener.Provider value={open}>
        <TurnArtifactCards
          chatId="chat-1"
          saves={{ turnId: "turn-1" }}
          response={undefined}
        />
      </ArtifactTabOpener.Provider>
    </TestReads>,
  );
  await userEvent.click(await screen.findByRole("button"));
  expect(open).toHaveBeenCalledWith({
    id: "art-1",
    version: null,
    title: "Checkout flow",
  });
});
