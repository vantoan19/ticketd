// @vitest-environment jsdom
import {
  act,
  cleanup,
  renderHook,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { webcrypto } from "node:crypto";
import userEvent from "@testing-library/user-event";
import { attachments } from "@/lib/api/attachments";
import * as workspace from "@/lib/api/workspace-id";
import { ChatPictureGallery } from "./ChatPictureGallery";
import {
  ChatClientContext,
  transcriptItemSchema,
  type TranscriptItem,
} from "./client";
import { createMockChatClient } from "./mock-client";
import { clearQuoteDrafts, quoteDraft, useQuotes } from "./quotes";

afterEach(() => {
  cleanup();
  clearQuoteDrafts();
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const pictureId = (index: number) =>
  `00000000-0000-4000-8000-${String(index).padStart(12, "0")}`;

test("marks points and areas by pointer or keyboard without sending the picture", async () => {
  vi.stubGlobal("crypto", webcrypto);
  vi.spyOn(workspace, "readWorkspaceId").mockResolvedValue("review-workspace");
  const client = createMockChatClient();
  client.listStepPictures = async () => [pictureId(0), pictureId(1)];
  client.readStepPicture = async () => Uint8Array.of(137, 80, 78, 71);
  const send = vi.spyOn(client, "send");
  const showDraft = vi.fn();
  render(
    <ChatClientContext value={client}>
      <ChatPictureGallery
        chatId="review-chat"
        onShowDraft={showDraft}
        items={steps(2)}
        requested={pictureId(0)}
        links={[]}
        canReview
      />
    </ChatClientContext>,
  );
  const button = await screen.findByRole("button", {
    name: "Comment on a spot",
  });
  await waitFor(() => expect(button.hasAttribute("disabled")).toBe(false));
  const picker = () =>
    screen.getByRole("application", { name: /Pick a region/ });
  fireEvent.click(button);
  expect(document.activeElement).toBe(picker());
  fireEvent.keyDown(picker(), { key: "Escape" });
  expect(screen.queryByRole("application")).toBeNull();
  expect(document.activeElement).toBe(button);

  fireEvent.click(button);
  fireEvent.keyDown(picker(), { key: "Enter" });
  const note = screen.getByRole("textbox", { name: "Comment on a spot" });
  fireEvent.change(note, { target: { value: "Keep this text" } });
  fireEvent.keyDown(note, { key: "ArrowRight" });
  expect(document.activeElement).toBe(note);
  expect(screen.getByDisplayValue("Keep this text")).toBe(note);
  fireEvent.keyDown(note, { key: "Escape" });
  expect(document.activeElement).toBe(button);
  fireEvent.click(button);
  vi.spyOn(picker().parentElement!, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 200, 100),
  );
  fireEvent.pointerDown(picker(), { button: 0, clientX: 50, clientY: 25 });
  fireEvent.pointerUp(picker(), { button: 0, clientX: 50, clientY: 25 });
  const add = (words: string) => {
    fireEvent.change(
      screen.getByRole("textbox", { name: "Comment on a spot" }),
      { target: { value: words } },
    );
    fireEvent.click(screen.getByRole("button", { name: "Add to chat" }));
  };
  add("Align with this point.");
  expect(await screen.findByRole("button", { name: "Pin 1" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Comment on a spot" }));
  fireEvent.keyDown(picker(), { key: "ArrowRight" });
  fireEvent.keyDown(picker(), { key: "ArrowRight", shiftKey: true });
  fireEvent.keyDown(picker(), { key: "ArrowDown", shiftKey: true });
  fireEvent.keyDown(picker(), { key: "Enter" });
  add("Keep these inside the box.");
  expect(await screen.findByRole("button", { name: "Pin 2" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Comment on a spot" }));
  vi.spyOn(picker().parentElement!, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 200, 100),
  );
  fireEvent.pointerDown(picker(), { button: 0, clientX: 20, clientY: 15 });
  fireEvent.pointerMove(picker(), { clientX: 80, clientY: 40 });
  fireEvent.pointerUp(picker(), { button: 0, clientX: 80, clientY: 40 });
  add("Check all of this area.");
  expect(await screen.findByRole("button", { name: "Pin 3" })).toBeTruthy();
  expect(
    quoteDraft("review-chat").map((draft) => draft.picture?.region),
  ).toEqual([
    { kind: "image_region", x: 2500, y: 2500, width: 0, height: 0 },
    { kind: "image_region", x: 5200, y: 5000, width: 200, height: 200 },
    { kind: "image_region", x: 1000, y: 1500, width: 3000, height: 2500 },
  ]);
  expect(showDraft).not.toHaveBeenCalled();
  expect(send).not.toHaveBeenCalled();
});

test("switching the missing picture to replace discards the previous spot editor", async () => {
  vi.stubGlobal("crypto", webcrypto);
  vi.spyOn(workspace, "readWorkspaceId").mockResolvedValue("review-workspace");
  const client = createMockChatClient();
  client.listStepPictures = async () => [pictureId(0)];
  client.readStepPicture = async () => Uint8Array.of(137, 80, 78, 71);
  const draft = renderHook(() => useQuotes("replace-chat", true));
  render(
    <ChatClientContext value={client}>
      <ChatPictureGallery
        chatId="replace-chat"
        items={steps(1)}
        requested={pictureId(0)}
        links={[]}
        canReview
      />
    </ChatClientContext>,
  );
  const button = await screen.findByRole("button", {
    name: "Comment on a spot",
  });
  await waitFor(() => expect(button.hasAttribute("disabled")).toBe(false));
  act(() => {
    for (const name of ["first", "second"]) {
      draft.result.current.addPictureComment(
        {
          source: { kind: "local", path: name + ".png" },
          title: name,
          digest: "0".repeat(64),
          recipient: name,
          region: {
            kind: "image_region",
            x: 5000,
            y: 5000,
            width: 0,
            height: 0,
          },
        },
        name,
      );
    }
  });
  const original = quoteDraft("replace-chat");
  const pick = () => {
    fireEvent.click(button);
    fireEvent.keyDown(screen.getByRole("application"), { key: "Enter" });
  };
  act(() => draft.result.current.replacePicture(original[0]!.id));
  pick();
  expect(screen.getByDisplayValue("first")).toBeTruthy();
  act(() => draft.result.current.replacePicture(original[1]!.id));
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(quoteDraft("replace-chat")).toEqual(original);
  pick();
  expect(screen.getByDisplayValue("second")).toBeTruthy();
  act(() => draft.result.current.editComment(original[1]!.id, "updated"));
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(quoteDraft("replace-chat").map(({ text }) => text)).toEqual([
    "first",
    "updated",
  ]);
});

function steps(
  count: number,
  source: "inline" | "verified_file" = "inline",
  captures?: number[],
): TranscriptItem[] {
  return Array.from({ length: count }, (_, index) => ({
    kind: "steps",
    id: `step-${index}`,
    at: "2027-01-01T10:10:10Z",
    steps: [
      {
        kind: "other",
        target: `Page ${index + 1}`,
        started_at: "2027-01-01T10:11:12Z",
        pictures: [
          {
            id: pictureId(index),
            kind: "screenshot",
            width: 1280,
            height: 2708,
            source,
            capture: captures && { captured_at_ms: captures[index] },
          },
        ],
      },
    ],
  }));
}

test("rechecks the Turn pair and withdraws comparison when either side expires", async () => {
  const client = createMockChatClient();
  const before = pictureId(0);
  const after = pictureId(1);
  const captures = [20, 23].map((minute) => Date.UTC(2027, 0, 1, 10, minute));
  let available = [before, after];
  client.listStepPictures = async () => available;
  client.readStepPicture = async () => Uint8Array.of(137, 80, 78, 71);
  client.compareStepPictures = vi.fn(async () => ({
    same: false,
    region: [12, 50, 40, 10] as [number, number, number, number],
  }));
  render(
    <ChatClientContext value={client}>
      <ChatPictureGallery
        chatId="chat"
        items={steps(2, "inline", captures)}
        links={[]}
        requested={after}
        pair={{ stepId: "last", before, after }}
      />
    </ChatClientContext>,
  );
  const choice = await screen.findByRole("button", { name: "Before" });
  expect(client.compareStepPictures).toHaveBeenCalledWith(
    "chat",
    "last",
    before,
    after,
  );
  expect(screen.getAllByRole("figure")).toHaveLength(2);
  const clock = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });
  const times = captures.map(clock.format).join(" and ");
  expect(screen.getByText(times)).toBeTruthy();
  fireEvent.click(choice);
  await screen.findByRole("img", { name: "Page 1" });
  expect(screen.queryByText(times)).toBeNull();
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Before" }),
    ),
  );
  expect(
    screen.getByRole("button", { name: "Before" }).getAttribute("aria-pressed"),
  ).toBe("true");
  available = [before];
  await waitFor(
    () => expect(screen.queryByRole("button", { name: "After" })).toBeNull(),
    { timeout: 3000 },
  );
  expect(screen.getByRole("img", { name: "Page 1" })).toBeTruthy();
});

test("opens the newest screenshot from 200 entries and follows until keyboard navigation", async () => {
  const client = createMockChatClient();
  client.listStepPictures = async () =>
    steps(203).flatMap((item) =>
      item.kind === "steps" ? [item.steps[0]!.pictures![0]!.id] : [],
    );
  const read = vi
    .spyOn(client, "readStepPicture")
    .mockResolvedValue(Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10));
  const jump = vi.fn();
  const gallery = (count: number) => (
    <ChatClientContext value={client}>
      <ChatPictureGallery
        chatId="chat-1"
        items={steps(count)}
        requested={pictureId(199)}
        links={[]}
        onShowInChat={jump}
      />
    </ChatClientContext>
  );
  const { rerender } = render(gallery(200));
  await screen.findByText("200 of 200");
  expect(
    screen.getByRole("button", { name: "Newest" }).getAttribute("aria-pressed"),
  ).toBe("true");
  expect(screen.getByText("Image size 1280 × 2708 px")).toBeTruthy();
  expect(screen.getByText(/^Step started /).getAttribute("datetime")).toBe(
    "2027-01-01T10:11:12.000Z",
  );
  expect(read.mock.calls.filter((call) => call[2])).toEqual([
    ["chat-1", pictureId(199), true],
  ]);
  expect(read.mock.calls.length).toBeLessThan(18);
  rerender(gallery(201));
  await screen.findByText("201 of 201");
  const preview = screen.getByRole("region", { name: "Screenshot preview" });
  preview.focus();
  fireEvent.keyDown(preview, { key: "ArrowLeft" });
  expect(document.activeElement).toBe(
    screen.getByRole("region", { name: "Screenshots" }),
  );
  fireEvent.keyDown(document.activeElement!, {
    key: "ArrowRight",
  });
  await screen.findByText("201 of 201");
  fireEvent.keyDown(document.activeElement!, {
    key: "ArrowLeft",
  });
  rerender(gallery(202));
  await waitFor(() => expect(screen.getByText("200 of 202")).toBeTruthy());
  expect(
    screen.getByRole("button", { name: "Newest" }).getAttribute("aria-pressed"),
  ).toBe("false");
  fireEvent.click(screen.getByRole("button", { name: "Show in Chat" }));
  expect(jump).toHaveBeenCalledWith("step-199:0", null);
});

test.each([
  ["inline", undefined, "Preview expired"],
  ["verified_file", undefined, "Preview unavailable"],
  ["verified_file", "gone", "File no longer available"],
  ["verified_file", "changed", "The original file changed"],
] as const)(
  "keeps an unavailable %s screenshot at its saved position",
  async (source, status, reason) => {
    const client = createMockChatClient();
    client.listStepPictures = async () => [
      pictureId(0),
      pictureId(2),
      ...(status ? [{ id: pictureId(1), status }] : []),
    ];
    vi.spyOn(client, "readStepPicture").mockImplementation(async (_chat, id) =>
      id === pictureId(1) ? new Uint8Array() : Uint8Array.of(137, 80, 78, 71),
    );
    render(
      <ChatClientContext value={client}>
        <ChatPictureGallery
          chatId="chat-1"
          items={steps(3, source)}
          requested={pictureId(1)}
          links={[]}
        />
      </ChatClientContext>,
    );
    expect(await screen.findByText("2 of 3")).toBeTruthy();
    expect(
      await within(
        screen.getByRole("region", { name: "Screenshot preview" }),
      ).findByText(reason),
    ).toBeTruthy();
    if (status === "gone") {
      expect(
        screen.getByText("The original file was removed or moved."),
      ).toBeTruthy();
    }
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "More actions" })
        .disabled,
    ).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    expect(await screen.findByText("3 of 3")).toBeTruthy();
  },
);

test("arrow keys keep focus on the selected thumbnail over both sides of a page boundary", async () => {
  const client = createMockChatClient();
  render(
    <ChatClientContext value={client}>
      <ChatPictureGallery
        chatId="chat-1"
        items={steps(10)}
        requested={pictureId(7)}
        links={[]}
      />
    </ChatClientContext>,
  );
  const eighth = screen.getByRole("button", { name: "Screenshot 8: Page 8" });
  eighth.focus();
  fireEvent.keyDown(eighth, { key: "ArrowRight" });
  const ninth = screen.getByRole("button", { name: "Screenshot 9: Page 9" });
  expect(document.activeElement).toBe(ninth);
  fireEvent.keyDown(ninth, { key: "ArrowLeft" });
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Screenshot 8: Page 8" }),
  );
});

test("shows capture metadata independently of the image size and Step timestamp", async () => {
  const client = createMockChatClient();
  const id = pictureId(0);
  const shot = transcriptItemSchema.parse({
    kind: "steps",
    id: "step",
    at: "2027-01-01T10:00:00Z",
    steps: [
      {
        kind: "other",
        target: "Screenshot",
        started_at: "2027-01-01T11:00:00Z",
        pictures: [
          {
            id,
            kind: "screenshot",
            width: 1280,
            height: 2708,
            capture: {
              viewport: { width: 640, height: 480 },
              captured_at_ms: Date.parse("2027-01-01T11:30:00Z"),
              theme: "dark",
              url: "https://private.example/?token=secret",
            },
          },
        ],
      },
    ],
  });
  render(
    <ChatClientContext value={client}>
      <ChatPictureGallery
        chatId="chat-1"
        items={[shot]}
        requested={id}
        links={[]}
      />
    </ChatClientContext>,
  );
  expect(screen.getByText("Image size 1280 × 2708 px")).toBeTruthy();
  expect(screen.getByText("640 × 480")).toBeTruthy();
  expect(screen.getByText("Viewport 640 × 480 CSS px")).toBeTruthy();
  expect(screen.getByText("Dark theme")).toBeTruthy();
  expect(screen.getByText(/^Captured /).getAttribute("datetime")).toBe(
    "2027-01-01T11:30:00.000Z",
  );
  expect(JSON.stringify(shot)).not.toContain("token=secret");
});

test("attaching rechecks the original when the preview is still on screen", async () => {
  const user = userEvent.setup();
  const client = createMockChatClient();
  let available = true;
  client.listStepPictures = async () =>
    available ? [pictureId(0)] : [{ id: pictureId(0), status: "gone" }];
  vi.spyOn(client, "readStepPicture").mockImplementation(async () =>
    available ? Uint8Array.of(137, 80, 78, 71) : new Uint8Array(),
  );
  const write = vi.spyOn(attachments, "upload");
  render(
    <ChatClientContext value={client}>
      <ChatPictureGallery
        chatId="chat-1"
        items={steps(1, "verified_file")}
        requested={pictureId(0)}
        links={[
          {
            kind: "ticket",
            id: "ticket",
            reference: "T-TEST",
            title: "Print panel",
            status: "In progress",
          },
        ]}
      />
    </ChatClientContext>,
  );
  await screen.findByRole("img", { name: "Page 1" });
  expect(write).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "More actions" }));
  const attach = await screen.findByRole("menuitem", {
    name: "Attach to T-TEST",
  });
  available = false;
  await user.click(attach);
  expect(
    await within(
      screen.getByRole("region", { name: "Screenshot preview" }),
    ).findByText(
      "The original file was removed or moved.",
      {},
      { timeout: 5000 },
    ),
  ).toBeTruthy();
  expect(write).not.toHaveBeenCalled();
});
