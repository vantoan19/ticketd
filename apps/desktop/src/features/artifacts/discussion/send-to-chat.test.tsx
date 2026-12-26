// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { ChatClientContext } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { createMockChatClient } from "@/features/chats/mock-client";
import { NEW_CHAT } from "@/features/chats/quotes";
import {
  ChatRequestsContext,
  type ChatRequests,
} from "@/features/chats/use-chats";
import { agentRequests } from "@/lib/api/agent-requests";
import {
  artifactFeedback,
  type ArtifactFeedback,
} from "@/lib/api/artifact-feedback";
import { draftText } from "./feedback-draft";
import { SendToChatDialog } from "./SendToChatDialog";

vi.mock("@/lib/api/artifact-feedback", () => ({ artifactFeedback: vi.fn() }));
vi.mock("@/lib/api/agent-requests", () => ({
  agentRequests: { list: vi.fn() },
}));

const reference = (
  id: string,
  title: string,
  number: number,
  patch: Partial<ArtifactFeedback> = {},
): ArtifactFeedback => ({
  discussion_id: id,
  artifact_id: title,
  version_id: `${title}-${number}`,
  title,
  artifact_type: "design",
  number,
  saved_by: null,
  member: "index.html",
  primary: true,
  locator: {
    kind: "html_passage",
    page: "payment.html",
    selector: "button",
    quote: `Words of ${id}`,
    heading: "Payment",
    excerpt: `Words of ${id}`,
  },
  available: true,
  comments: [{ agent: null, body: `Said on ${id}` }],
  link: `ticketd://artifact/w/${title}~${number}`,
  ...patch,
});

const all = [
  reference("d1", "Checkout", 3),
  reference("d2", "Checkout", 2),
  reference("d3", "Coast print", 1),
];
const requestChat = vi.fn<ChatRequests["requestChat"]>();

function show() {
  const client = createMockChatClient();
  const send = vi.spyOn(client, "send");
  const create = vi.spyOn(client, "createChat");
  render(
    <ChatClientContext value={client}>
      <ChatRequestsContext
        value={{ openRequest: null, chatRequest: null, requestChat }}
      >
        <SendToChatDialog
          subject={{ discussionId: "d1" }}
          originChatId={null}
          cover={() => <img alt="preview" />}
          onClose={() => {}}
        />
      </ChatRequestsContext>
    </ChatClientContext>,
  );
  return { client, send, create };
}

beforeEach(() => {
  vi.mocked(agentRequests.list).mockResolvedValue([]);
  vi.mocked(artifactFeedback).mockResolvedValue(all);
  requestChat.mockReset();
});
afterEach(cleanup);

describe("Send to Chat", () => {
  test("opens an unsent draft after what the composer already holds", async () => {
    const user = userEvent.setup();
    const { client, send, create } = show();
    const draft = draftOf(client, NEW_CHAT);
    draft.setText("Already here", []);
    await screen.findByText("Checkout · v3");
    await user.type(
      screen.getByRole("textbox", { name: "Message" }),
      "Please look",
    );
    await user.click(screen.getByRole("button", { name: "Open draft" }));

    await vi.waitFor(() =>
      expect(requestChat).toHaveBeenCalledWith({ kind: "new" }),
    );
    expect(draft.snapshot().text).toBe(
      `Already here\n\n${draftText("Please look", [all[0]!])}`,
    );
    expect(send).not.toHaveBeenCalled();
    expect(create).not.toHaveBeenCalled();
  });

  test("takes two versions and a second Artifact, only when picked", async () => {
    const user = userEvent.setup();
    const { client } = show();
    await screen.findByText("Checkout · v3");
    await user.click(
      screen.getByRole("button", { name: "Include related feedback" }),
    );
    for (const box of screen.getAllByRole("checkbox")) await user.click(box);
    await user.click(screen.getByRole("button", { name: "Open draft" }));

    await vi.waitFor(() => expect(requestChat).toHaveBeenCalled());
    const text = draftOf(client, NEW_CHAT).snapshot().text;
    for (const each of all) expect(text).toContain(each.link);
  });

  test("Cancel leaves the draft alone", async () => {
    const user = userEvent.setup();
    const { client } = show();
    await screen.findByText("Checkout · v3");
    await user.click(screen.getByRole("button", { name: "Cancel" }));

    expect(draftOf(client, NEW_CHAT).snapshot().text).toBe("");
    expect(requestChat).not.toHaveBeenCalled();
  });

  test("shows no preview or contents of a File that cannot be opened", async () => {
    vi.mocked(artifactFeedback).mockResolvedValue([
      reference("d1", "Checkout", 3, { available: false, locator: null }),
    ]);
    const user = userEvent.setup();
    const { client } = show();
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Checkout · v3");

    expect(within(dialog).queryByRole("img")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Open draft" }));
    await vi.waitFor(() => expect(requestChat).toHaveBeenCalled());
    const text = draftOf(client, NEW_CHAT).snapshot().text;
    expect(text).toContain("Not available on this computer");
    expect(text).toContain("Said on d1");
    expect(text).not.toContain("Words of");
  });
});
