// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { ArtifactAttempt } from "@/lib/api/artifact-attempts";
import type { ArtifactView } from "@/lib/api/artifacts";
import { DesignBoard } from "../design/DesignViewer";
import type { FrameState } from "../design/design-model";
import { VersionHistory } from "../history/VersionHistory";
import { AttemptStage } from "./AttemptStage";
import { librarySections } from "./library-sections";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  clearMocks();
});

const attempt: ArtifactAttempt = {
  id: "attempt",
  artifact_id: "a",
  title: "Checkout flow",
  artifact_type: "design",
  number: 4,
  starting_version_id: "v3",
  state: "unfinished",
  reason: "save_failed",
  error: "disk full",
  error_code: "disk_full",
  note: null,
  agent: "Designer",
  chat_id: null,
  started_at: "2026-12-01T10:00:00Z",
  last_activity_at: "2026-12-01T10:05:00Z",
  planned: 12,
  done: 8,
  unit: null,
  missing: [],
  version_id: null,
};

const view = {
  id: "a",
  title: "Checkout flow",
  current_version_id: "v3",
  current_number: 3,
  version_id: "v3",
  next_number: 4,
  files: [],
} as unknown as ArtifactView;

const actions = {
  onOpenCurrent: () => {},
  onKeep: () => {},
  onSaved: () => {},
  onDiscarded: () => {},
  onOpenChat: () => {},
};

/** A version that could not be saved, in the viewer's place. */
function notSaved() {
  const asked: string[] = [];
  mockIPC((command) => {
    asked.push(command);
    return command === "artifact_attempt"
      ? {
          ...attempt,
          parts: [],
          files: [],
          design: null,
          chat: null,
        }
      : null;
  });
  render(
    <AttemptStage attempt={attempt} view={view} outline {...actions}>
      <p>Current</p>
    </AttemptStage>,
  );
  return asked;
}

describe("a Design while it is written", () => {
  it("keeps every screen's place when one arrives", () => {
    const at = (hash: string) => ({ file: "index.html", query: "", hash });
    const design = {
      screens: ["Bag", "Payment", "Receipt"].map((title) => ({
        id: title,
        title,
        width: 340,
        height: 648,
        destination: at(title),
      })),
      states: [],
      flows: [],
    };
    const board = (states: Record<string, FrameState>) => (
      <DesignBoard
        design={design}
        session={null}
        frameStateOf={(id) => states[id] ?? "planned"}
        outline={false}
        incomplete
        places
      />
    );
    const places = () =>
      [...document.querySelectorAll(".design-places > li")].map(
        (place) => place.textContent,
      );
    const { rerender } = render(board({ Bag: "writing" }));
    const before = places();
    expect(before).toHaveLength(3);
    rerender(board({ Bag: "missing", Payment: "writing" }));
    expect(places().map((text) => text?.replace("Not written", ""))).toEqual(
      before,
    );
  });
});

describe("a version that wasn’t saved", () => {
  it("says what is safe after a full disk and saves again", async () => {
    const asked = notSaved();
    await screen.findByText(
      "The disk is full. Free some space, then save again. The 8 finished screens are safe, and v3 is still in use.",
    );
    fireEvent.click(screen.getByRole("button", { name: "Save again" }));
    await waitFor(() => expect(asked).toContain("retry_artifact_attempt"));
  });

  it("asks before it discards", async () => {
    const asked = notSaved();
    fireEvent.click(await screen.findByRole("button", { name: "Discard v4" }));
    const dialog = await screen.findByRole("dialog");
    expect(asked).not.toContain("discard_artifact_attempt");
    fireEvent.click(
      [...dialog.querySelectorAll("button")].find(
        (button) => button.textContent === "Discard v4",
      )!,
    );
    await waitFor(() => expect(asked).toContain("discard_artifact_attempt"));
  });
});

describe("the library", () => {
  it("groups what is being written and not saved above the days, with counts", () => {
    const now = Date.parse("2026-12-01T12:00:00Z");
    const writing = {
      ...attempt,
      id: "w",
      artifact_id: null,
      state: "writing" as const,
      reason: null,
    };
    const sections = librarySections({
      entries: [],
      attempts: [
        { attempt: writing, entry: null },
        {
          attempt: { ...attempt, id: "s", artifact_id: null },
          entry: null,
        },
        {
          attempt: {
            ...attempt,
            id: "u",
            artifact_id: null,
            reason: "stopped",
          },
          entry: null,
        },
      ],
      byProject: false,
      more: false,
      now,
    });
    expect(sections.map(({ name, count }) => ({ name, count }))).toEqual([
      { name: "Being written", count: 1 },
      { name: "Not saved", count: 1 },
      { name: "Today", count: 1 },
    ]);
  });
});

describe("version history", () => {
  it("offers neither Approve nor Restore for a version not finished", async () => {
    const version = (number: number) => ({
      id: `v${number}`,
      number,
      current: number === 3,
      saved_at: "2026-12-01T09:00:00Z",
      saved_by: null,
      device: null,
      note: null,
      restored_from: null,
      approvals: [],
      removed: false,
      contender: false,
      shared_base: false,
      draft_base: null,
      passed_over: [],
    });
    mockIPC((command) =>
      command === "artifact_versions" ? [version(3), version(2)] : null,
    );
    const history = (shownAttempt: string | null) => (
      <VersionHistory
        view={view}
        attempts={[{ ...attempt, reason: "stopped" }]}
        shownAttempt={shownAttempt}
        onAttempt={() => {}}
        retrying={false}
        onVersion={() => {}}
        onDialog={() => {}}
        onRetry={() => {}}
        narrow={false}
        onClose={() => {}}
      />
    );
    const { rerender } = render(history(null));
    await screen.findByText("Not finished");
    screen.getByRole("button", { name: /^Approve v3/ });
    rerender(history("attempt"));
    expect(screen.queryByRole("button", { name: /^Approve v/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Restore v/ })).toBeNull();
  });
});
