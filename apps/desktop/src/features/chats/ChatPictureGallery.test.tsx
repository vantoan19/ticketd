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
import userEvent from "@testing-library/user-event";
import { attachments } from "@/lib/api/attachments";
import { ChatPictureGallery } from "./ChatPictureGallery";
import {
  ChatClientContext,
  transcriptItemSchema,
  type TranscriptItem,
} from "./client";
import { createMockChatClient } from "./mock-client";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const pictureId = (index: number) =>
  `00000000-0000-4000-8000-${String(index).padStart(12, "0")}`;

function steps(
  count: number,
  source: "inline" | "verified_file" = "inline",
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
          },
        ],
      },
    ],
  }));
}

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
