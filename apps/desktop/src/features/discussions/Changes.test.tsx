// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { changes, type ChangeRequest } from "@/lib/api/discussion-changes";
import { Changes } from "./Changes";

vi.mock("@/lib/api/discussion-changes", () => ({
  changes: { list: vi.fn(), record: vi.fn() },
}));

const change = (
  check: ChangeRequest["check"],
  state: ChangeRequest["request"]["state"] = "answered",
): ChangeRequest => ({
  request: {
    id: "r1",
    discussion_id: "d1",
    agent_id: "a1",
    agent_name: "Reviewer",
    chat_id: "c1",
    question_entry_id: "e1",
    answer_entry_id: null,
    message_id: "m1",
    resumable: false,
    paused: false,
    state,
  },
  target: { kind: "folder", path: "/work/checkout" },
  check,
});

const show = (found: ChangeRequest, readOnly = false) => {
  vi.mocked(changes.list).mockResolvedValue([found]);
  const onRecorded = vi.fn();
  render(
    <Changes
      discussionId="d1"
      outcomes={[]}
      reloadKey="1"
      readOnly={readOnly}
      onRecorded={onRecorded}
      onShown={vi.fn()}
    />,
  );
  return onRecorded;
};

const openRow = async (name: string) =>
  fireEvent.click(await screen.findByRole("button", { name }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

describe("a change requested from a discussion", () => {
  const folderChanged: ChangeRequest["check"] = {
    state: "folder_changed",
    revision: "rev1",
    commits: ["abc"],
    committed: ["retry.rs"],
    uncommitted: ["notes.txt"],
  };

  it("shows what the folder gained and records the person's judgement", async () => {
    vi.mocked(changes.record).mockResolvedValue();
    const onRecorded = show(change(folderChanged));
    await openRow("Review code change");
    expect(
      await screen.findByText("1 commit, 1 uncommitted file in checkout"),
    ).toBeTruthy();
    expect(screen.getByText("notes.txt")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "Record as partly done" }),
    );

    await waitFor(() => expect(onRecorded).toHaveBeenCalled());
    expect(changes.record).toHaveBeenCalledWith("r1", "rev1", true);
  });

  it("offers nothing to record when the target reads as before", async () => {
    show(change({ state: "unchanged" }));
    await openRow("Requested change");
    expect(await screen.findByText(/reads as it did before/)).toBeTruthy();
    expect(screen.getByText(/ask again/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Record/ })).toBeNull();
  });

  it("says why a result cannot be confirmed", async () => {
    show(
      change({ state: "unverifiable", reason: "not a Git folder" }, "stopped"),
    );
    await openRow("Requested change");
    expect(await screen.findByText(/not a Git folder/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Record/ })).toBeNull();
  });

  it("keeps a refused record visible", async () => {
    vi.mocked(changes.record).mockRejectedValue({
      code: "change_not_verified",
      message: "the target changed since you looked at it",
    });
    show(change(folderChanged));
    await openRow("Review code change");
    fireEvent.click(
      await screen.findByRole("button", { name: "Record as done" }),
    );
    expect(await screen.findByRole("alert")).toBeTruthy();
  });
});
