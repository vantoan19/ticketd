// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  transcriptItemSchema,
  type StepPicture,
} from "./client";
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
  client.listStepPictures = async () => pictures.map(({ id }) => id);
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

test.each([
  ["inline", "Preview expired"],
  ["verified_file", "File no longer available"],
] as const)(
  "loss of a %s picture removes the mounted and zoomed images without downloading them again",
  async (source, title) => {
    const client = createMockChatClient();
    const picture: StepPicture = {
      id: "00000000-0000-4000-8000-000000000001",
      kind: "screenshot",
      width: 320,
      height: 200,
      source,
    };
    let available = true;
    const listStepPictures = vi.fn(async (chatId: string) =>
      chatId !== "chat-1"
        ? []
        : available
          ? [picture.id]
          : source === "verified_file"
            ? [{ id: picture.id, status: "gone" as const }]
            : [],
    );
    const read = vi
      .spyOn(client, "readStepPicture")
      .mockResolvedValue(Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10));
    const { container } = render(
      <ChatClientContext value={{ ...client, listStepPictures }}>
        <ChatFilesContext value={{ folder: "demo", chatId: "chat-1" }}>
          <StepRow
            step={{ kind: "other", target: "Browser", pictures: [picture] }}
            harness="Claude Code"
            live={false}
          />
        </ChatFilesContext>
      </ChatClientContext>,
    );
    const tile = screen.getByRole("button", { name: "Open screenshot 1" });
    await waitFor(() =>
      expect(tile.querySelector("img")?.src).toMatch(/^data:image\/png;/),
    );
    fireEvent.click(tile);
    const dialog = await screen.findByRole("dialog");
    await waitFor(() =>
      expect(dialog.querySelector("img")?.src).toMatch(/^data:image\/png;/),
    );
    fireEvent.keyDown(
      within(dialog).getByRole("region", { name: "Screenshot" }),
      { key: "+" },
    );
    await waitFor(() =>
      expect(listStepPictures.mock.calls).toEqual([["chat-1"]]),
    );

    available = false;
    expect(
      await within(dialog).findByText(title, {}, { timeout: 5000 }),
    ).toBeTruthy();
    expect(tile.textContent).toContain(title);
    expect(screen.getByText("Used Browser")).toBeTruthy();
    if (source === "verified_file") {
      const description = "The original file was removed or moved.";
      expect(within(dialog).getByText(description)).toBeTruthy();
      expect(tile.textContent).toContain(description);
    }
    expect(dialog.querySelector("img")).toBeNull();
    expect(container.querySelector("img")).toBeNull();
    expect(read.mock.calls).toEqual([
      ["chat-1", picture.id, false],
      ["chat-1", picture.id, true],
    ]);
  },
);

test("a Claude Read can open its ordinary scoped file while untrusted picture sources stay unavailable", async () => {
  const client = createMockChatClient();
  const open = vi.fn();
  const read = vi.spyOn(client, "readStepPicture");
  const local = vi.spyOn(client, "readLocalImage");
  const inline = {
    id: "00000000-0000-4000-8000-000000000001",
    kind: "opened_image",
    width: null,
    height: null,
    source: "inline",
  };
  const transcript = transcriptItemSchema.parse({
    kind: "steps",
    id: "read",
    at: "",
    steps: [
      {
        kind: "read",
        target: "diagram.png",
        targets: [{ text: "diagram.png" }],
        output: "[image]",
        pictures: [
          { ...inline, source: "local", path: "../private.png" },
          { ...inline, width: 4096, height: 4096 },
          { ...inline, id: "bad-id" },
          inline,
        ],
      },
    ],
  });
  if (transcript.kind !== "steps") throw new Error("expected Steps");
  expect(transcript.steps[0]?.pictures).toEqual([inline]);
  render(
    <ChatClientContext value={client}>
      <ChatFilesContext
        value={{ folder: "demo", chatId: "chat-1", preview: open }}
      >
        <StepRow
          step={transcript.steps[0]!}
          harness="Claude Code"
          live={false}
        />
      </ChatFilesContext>
    </ChatClientContext>,
  );
  const tile = screen.getByRole("button", { name: "Open opened image 1" });
  expect(tile.textContent).toContain("Preview unavailable");
  fireEvent.click(screen.getByRole("button", { name: "Open diagram.png" }));
  expect(open).toHaveBeenCalledWith(
    expect.objectContaining({ kind: "file", path: "diagram.png" }),
    expect.any(HTMLElement),
  );
  expect(read).not.toHaveBeenCalled();
  expect(local).not.toHaveBeenCalled();
});

test("an unverified Codex original is explained without reading the file", async () => {
  const client = createMockChatClient();
  const read = vi.spyOn(client, "readStepPicture");
  const local = vi.spyOn(client, "readLocalImage");
  const transcript = transcriptItemSchema.parse({
    kind: "steps",
    id: "view-image",
    at: "",
    steps: [
      {
        kind: "other",
        target: "View image",
        targets: [{ text: "View image" }],
        pictures: [
          {
            id: "00000000-0000-4000-8000-000000000001",
            kind: "opened_image",
            width: null,
            height: null,
            source: "unverified_file",
          },
        ],
      },
    ],
  });
  if (transcript.kind !== "steps") throw new Error("expected Steps");
  render(
    <ChatClientContext value={client}>
      <ChatFilesContext value={{ folder: "demo", chatId: "chat-1" }}>
        <StepRow step={transcript.steps[0]!} harness="Codex" live={false} />
      </ChatFilesContext>
    </ChatClientContext>,
  );
  expect(await screen.findByText("Preview unavailable")).toBeTruthy();
  expect(read).not.toHaveBeenCalled();
  expect(local).not.toHaveBeenCalled();
});
