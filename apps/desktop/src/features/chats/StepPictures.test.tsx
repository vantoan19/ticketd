// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext, type StepPicture } from "./client";
import { ChatFilesContext } from "./files";
import { createMockChatClient } from "./mock-client";
import { StepRow } from "./Transcript";

afterEach(cleanup);

test("a Step loads the newest thumbnails inline and rechecks the original when opened", async () => {
  const client = createMockChatClient();
  const read = vi
    .spyOn(client, "readStepPicture")
    .mockImplementation(async (_chatId, _id, original) =>
      original
        ? new Uint8Array()
        : Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10),
    );
  const pictures: StepPicture[] = Array.from({ length: 6 }, (_, index) => ({
    id: `00000000-0000-4000-8000-00000000000${index}`,
    kind: "screenshot",
    width: 1600,
    height: 800,
  }));
  render(
    <ChatClientContext value={client}>
      <ChatFilesContext value={{ folder: "demo", chatId: "chat-1" }}>
        <StepRow
          step={{
            kind: "other",
            target: "Browser",
            pictures,
            sourceKeys: ["step:0"],
          }}
          harness="Claude Code"
          live={false}
        />
      </ChatFilesContext>
    </ChatClientContext>,
  );
  const inline = await screen.findByRole("button", {
    name: "Open screenshot 6",
  });
  expect(read.mock.calls).toEqual([["chat-1", pictures[5]!.id, false]]);
  fireEvent.click(inline);
  const dialog = await screen.findByRole("dialog");
  expect(await within(dialog).findByText("Preview expired")).toBeTruthy();
  expect(read).toHaveBeenLastCalledWith("chat-1", pictures[5]!.id, true);
  fireEvent.keyDown(dialog, { key: "Escape" });
  fireEvent.click(
    screen.getByRole("button", { name: "Open 5 earlier pictures" }),
  );
  await screen.findByRole("heading", { name: "Screenshot 5 of 6" });
  expect(read).toHaveBeenLastCalledWith("chat-1", pictures[4]!.id, true);
});
