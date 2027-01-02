// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext, type StepPicture } from "./client";
import { ChatFilesContext } from "./files";
import { createMockChatClient } from "./mock-client";
import { TurnScreenshots } from "./TurnScreenshots";

afterEach(cleanup);

const page = "32d119ad-80f1-4638-abc3-786e1dc6325f";
const shot = (
  id: string,
  capture: StepPicture["capture"] = {
    page_id: page,
    theme: "light",
    viewport: { width: 640, height: 360 },
  },
): StepPicture => ({
  id,
  kind: "screenshot",
  width: 640,
  height: 360,
  capture,
});
test.each(["before", "after"])(
  "loss of %s removes a pair and its sameness claim",
  async (lost) => {
    const client = createMockChatClient();
    let ids = ["before", "after", "another"];
    client.listStepPictures = async () => ids;
    client.readStepPicture = async () =>
      Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10);
    client.compareStepPictures = vi.fn(async () => ({
      same: true,
      region: null,
    }));
    const before = shot("before");
    const after = shot("after");
    client.turnScreenshots = vi.fn(async () => ({
      pictures: [before, shot("another"), after],
      before,
      after,
      changed_since: 1,
    }));
    const preview = vi.fn();
    render(
      <ChatClientContext value={client}>
        <ChatFilesContext value={{ folder: "demo", preview }}>
          <TurnScreenshots
            chatId="chat-1"
            source={{ stepId: "screenshot-step", history: [] }}
          />
        </ChatFilesContext>
      </ChatClientContext>,
    );
    expect(
      await screen.findByText("Before and after look the same"),
    ).toBeTruthy();
    expect(screen.getByText("1 file changed since")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Open after" }));
    expect(preview).toHaveBeenCalledWith(
      expect.objectContaining({
        pictureId: "after",
        pair: { stepId: "screenshot-step", before: "before", after: "after" },
      }),
      expect.any(HTMLElement),
    );
    fireEvent.click(screen.getByRole("button", { name: "All 3 screenshots" }));
    expect(preview).toHaveBeenCalledWith(
      { kind: "pictures", pictureId: "after", title: "Screenshots" },
      expect.any(HTMLElement),
    );
    ids = ids.filter((id) => id !== lost);
    await waitFor(
      () => {
        expect(screen.queryByText("Before and after look the same")).toBeNull();
        expect(screen.queryByRole("button", { name: "Open after" })).toBeNull();
        expect(
          screen.getAllByRole("button", { name: "Open screenshot" }),
        ).toHaveLength(2);
      },
      { timeout: 2500 },
    );
    expect(client.turnScreenshots).toHaveBeenCalledExactlyOnceWith(
      "chat-1",
      "screenshot-step",
    );
    expect(client.compareStepPictures).toHaveBeenCalledExactlyOnceWith(
      "chat-1",
      "screenshot-step",
      "before",
      "after",
    );
  },
);
