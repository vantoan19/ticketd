// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { changes, type ChangeRequest } from "@/lib/api/discussion-changes";
import { Changes } from "./Changes";
import { RequestChange } from "./RequestChange";

vi.mock("@/features/agents/client", () => ({
  agentsClient: {
    list: () => Promise.resolve([{ id: "a1", name: "Reviewer" }]),
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: () => Promise.resolve("/work/checkout"),
}));

vi.mock("@/lib/api/discussion-changes", () => ({
  changes: { list: vi.fn(), record: vi.fn(), request: vi.fn() },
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
    />,
  );
  return onRecorded;
};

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
    expect(await screen.findByText(/reads as it did before/)).toBeTruthy();
    expect(screen.getByText(/ask again/)).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("says why a result cannot be confirmed", async () => {
    show(
      change({ state: "unverifiable", reason: "not a Git folder" }, "stopped"),
    );
    expect(await screen.findByText(/not a Git folder/)).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("keeps a refused record visible", async () => {
    vi.mocked(changes.record).mockRejectedValue({
      code: "change_not_verified",
      message: "the target changed since you looked at it",
    });
    show(change(folderChanged));
    fireEvent.click(
      await screen.findByRole("button", { name: "Record as done" }),
    );
    expect(await screen.findByRole("alert")).toBeTruthy();
  });
});

describe("asking for a change", () => {
  beforeEach(() => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
  });
  const form = () => {
    const onSaved = vi.fn();
    render(
      <RequestChange
        discussionId="d1"
        documentId="doc1"
        onSaved={onSaved}
        onCancel={vi.fn()}
      />,
    );
    return onSaved;
  };
  const describeChange = async (words: string) => {
    await screen.findAllByText("Reviewer");
    fireEvent.change(screen.getByRole("textbox", { name: "Change to make" }), {
      target: { value: words },
    });
  };

  it("sends the words with this Document as the target", async () => {
    vi.mocked(changes.request).mockResolvedValue();
    const onSaved = form();
    await describeChange("Cap retries at three.");
    fireEvent.click(screen.getByRole("button", { name: "Send request" }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(changes.request).toHaveBeenCalledWith(
      expect.objectContaining({
        discussion_id: "d1",
        agent_id: "a1",
        question: "Cap retries at three.",
        target: { kind: "document", id: "doc1" },
      }),
    );
  });

  it("targets a chosen folder and retries a lost send under the same ID", async () => {
    vi.mocked(changes.request)
      .mockRejectedValueOnce(new Error("unsupported"))
      .mockResolvedValue();
    const onSaved = form();
    await describeChange("Cap retries at three.");
    fireEvent.click(screen.getByRole("radio", { name: "Code in a folder" }));
    fireEvent.click(screen.getByRole("button", { name: "Choose folder" }));
    expect(await screen.findByText("/work/checkout")).toBeTruthy();
    const send = screen.getByRole("button", { name: "Send request" });
    fireEvent.click(send);
    expect(await screen.findByRole("alert")).toBeTruthy();
    fireEvent.click(send);
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    const [first, second] = vi.mocked(changes.request).mock.calls;
    expect(second![0].request_id).toBe(first![0].request_id);
    expect(second![0].target).toEqual({
      kind: "folder",
      path: "/work/checkout",
    });
  });
});
