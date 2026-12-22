// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  FileDiscussionCrumb,
  useFileDiscussionSource,
} from "./FileDiscussionCrumb";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/features/attachments/AttachmentPreview", () => ({
  AttachmentPreview: (props: {
    target: { id: string };
    discussionId: string;
    onClose: () => void;
  }) => (
    <button type="button" onClick={props.onClose}>
      Viewer of {props.target.id} at {props.discussionId}
    </button>
  ),
}));
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

function Chat() {
  const source = useFileDiscussionSource("chat-1");
  return source ? <FileDiscussionCrumb {...source} /> : <p>No way back</p>;
}

test("a File discussion's Chat opens the File at that discussion and returns", async () => {
  vi.mocked(invoke).mockResolvedValue({
    discussion_id: "d1",
    source: { kind: "attachment", id: "f1" },
  });
  const user = userEvent.setup();
  render(<Chat />);

  const back = await screen.findByRole("button", { name: "Back to the place" });
  expect(invoke).toHaveBeenCalledWith("chat_source", { chatId: "chat-1" });
  await user.click(back);
  await user.click(screen.getByRole("button", { name: "Viewer of f1 at d1" }));
  expect(screen.queryByRole("button", { name: /Viewer of/ })).toBeNull();
});

test.each([
  null,
  { discussion_id: "d1", source: { kind: "document", id: "doc" } },
])(
  "a Chat that is not about a File offers no way back to one",
  async (found) => {
    vi.mocked(invoke).mockResolvedValue(found);
    render(<Chat />);
    await vi.waitFor(() => expect(invoke).toHaveBeenCalled());
    expect(screen.getByText("No way back")).toBeTruthy();
  },
);
