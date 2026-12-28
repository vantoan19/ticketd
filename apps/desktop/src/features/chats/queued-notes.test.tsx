// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ChatQueueSection } from "@/features/chats/ActivityDock";
import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";

afterEach(cleanup);

it("counts the notes that go with a queued message on its row", async () => {
  const client = createMockChatClient();
  const note = { note_id: "n1", body: "Gift box", changed: false, gone: false };
  client.sharedNotes = vi
    .fn()
    .mockResolvedValue([{ message_id: "q1", notes: [note] }]);
  render(
    <TooltipProvider>
      <ChatClientContext value={client}>
        <ChatQueueSection
          chat={chatState({
            id: "c1",
            title: "Launch order",
            queue: [{ id: "q1", text: "Tighten", editing: false }],
          })}
          onSendNow={async () => {}}
          queueEdits={[]}
          draftLocked={false}
          onEdit={() => {}}
          onRemove={() => {}}
          onResume={() => {}}
        />
      </ChatClientContext>
    </TooltipProvider>,
  );
  expect((await screen.findByRole("img", { name: "1 note" })).textContent).toBe(
    "1",
  );
});
