// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { TicketNavigation } from "@/features/tickets/navigation";
import { ChatMarkdown, ChatSendToChatProvider } from "./ChatMarkdown";
import { SentLinksContext } from "./files";
import { ChatClientContext, type ChatClient } from "./client";
import { createMockChatClient } from "./mock-client";

afterEach(cleanup);

test("Chat Markdown only draws an image accepted by the scoped host, with plain path fallback", async () => {
  const image = "data:image/png;base64,aW1hZ2U=";
  const readLocalImage = vi
    .fn<ChatClient["readLocalImage"]>()
    .mockImplementation(async (_chat, path) => {
      if (path === "art/results chart.png") return image;
      throw new Error("Not a Chat-folder image");
    });
  const open = vi.fn();
  render(
    <ChatClientContext value={{ ...createMockChatClient(), readLocalImage }}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source={[
          "![Results](<art/results chart.png>)",
          "![Private](../private.png)",
          "![Remote](https://example.test/remote.png)",
          "![Active](data:image/svg+xml;base64,PHN2Zz4=)",
        ].join("\n\n")}
        onOpen={open}
      />
    </ChatClientContext>,
  );
  const shown = await screen.findByRole("img", { name: "Results" });
  expect(shown.getAttribute("src")).toBe(image);
  expect(screen.getByText("../private.png")).toBeTruthy();
  expect(screen.getByText("https://example.test/remote.png")).toBeTruthy();
  expect(screen.getByText("data:image/svg+xml;base64,PHN2Zz4=")).toBeTruthy();
  expect(screen.getAllByRole("img")).toEqual([shown]);
  expect(readLocalImage.mock.calls).toEqual([
    ["c1", "art/results chart.png"],
    ["c1", "../private.png"],
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Open Results" }));
  expect(open).toHaveBeenCalledExactlyOnceWith(
    {
      kind: "image",
      path: "art/results chart.png",
      src: image,
      title: "results chart.png",
    },
    expect.any(HTMLElement),
  );
});

test("renders clickable file:line chips in prose while preserving inline code and URLs", () => {
  const onOpen = vi.fn();
  render(
    <ChatClientContext value={createMockChatClient()}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source="See src/auth/tokens.ts:42 and `storage.rs:43`, call `inlineFn()`, and visit https://example.com:8080/foo.ts:12."
        onOpen={onOpen}
      />
    </ChatClientContext>,
  );

  const chip1 = screen.getByRole("button", { name: "src/auth/tokens.ts:42" });
  const chip2 = screen.getByRole("button", { name: "storage.rs:43" });
  expect(chip1.className).toContain("file-line-chip");
  expect(chip2.className).toContain("file-line-chip");

  const code = screen.getByText("inlineFn()");
  expect(code.tagName).toBe("CODE");
  expect(screen.queryByRole("button", { name: /example\.com/ })).toBeNull();
  expect(screen.queryByRole("button", { name: /foo\.ts:12/ })).toBeNull();

  fireEvent.click(chip1);
  expect(onOpen).toHaveBeenCalledWith(
    { kind: "diff", title: "tokens.ts", path: "src/auth/tokens.ts", line: 42 },
    chip1,
  );

  fireEvent.click(chip2);
  expect(onOpen).toHaveBeenCalledWith(
    { kind: "diff", title: "storage.rs", path: "storage.rs", line: 43 },
    chip2,
  );
});

test("groups 2+ consecutive local media and PDF proofs into .rich-media-grid and opens preview", async () => {
  const beforeImg = "data:image/png;base64,YmVmb3Jl";
  const afterImg = "data:image/png;base64,YWZ0ZXI=";
  const readLocalImage = vi
    .fn<ChatClient["readLocalImage"]>()
    .mockImplementation(async (_chat, path) => {
      if (path === "art/before.png") return beforeImg;
      if (path === "art/after.png") return afterImg;
      throw new Error("Missing");
    });
  const onOpen = vi.fn();

  const { container } = render(
    <ChatClientContext value={{ ...createMockChatClient(), readLocalImage }}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source={[
          "![Before](art/before.png)",
          "![After](art/after.png)",
          "[Release Audit](docs/audit.pdf)",
        ].join("\n\n")}
        onOpen={onOpen}
      />
    </ChatClientContext>,
  );

  const grid = container.querySelector(".rich-media-group .rich-media-grid");
  expect(grid).not.toBeNull();
  expect(within(grid as HTMLElement).getAllByText("PNG")).toHaveLength(2);
  expect(within(grid as HTMLElement).getByText("PDF")).toBeTruthy();

  const beforeBtn = await screen.findByRole("button", { name: "Open Before" });
  fireEvent.click(beforeBtn);
  expect(onOpen).toHaveBeenCalledWith(
    {
      kind: "image",
      title: "before.png",
      path: "art/before.png",
      src: beforeImg,
    },
    beforeBtn,
  );
});

test("renders standalone ticketd://ticket/ block links as WorkspaceEntityCard enriched via SentLinksContext", () => {
  const openTicket = vi.fn();
  render(
    <ChatClientContext value={createMockChatClient()}>
      <TicketNavigation.Provider value={openTicket}>
        <SentLinksContext.Provider
          value={{
            links: [
              {
                kind: "ticket",
                id: "t-692",
                reference: "T-UB692",
                title: "Add dev workspace guard",
                status: "In review",
              },
            ],
            trashed: [],
          }}
        >
          <ChatMarkdown
            chatId="c1"
            folder="/work/project"
            source="[T-UB692](ticketd://ticket/T-UB692)"
            onOpen={vi.fn()}
          />
        </SentLinksContext.Provider>
      </TicketNavigation.Provider>
    </ChatClientContext>,
  );

  expect(screen.getByText("Add dev workspace guard")).toBeTruthy();
  expect(screen.getByText("In review")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open T-UB692" }));
  expect(openTicket).toHaveBeenCalledExactlyOnceWith("T-UB692");
});

test("renders visual and ticketd-visual fenced blocks wired to ChatSendToChatContext", () => {
  const sendToChat = vi.fn();
  const payload = JSON.stringify({
    title: "Diff Summary",
    kpis: [{ label: "Files", value: "4" }],
    prompt: "Check the 4 modified files.",
  });

  render(
    <ChatClientContext value={createMockChatClient()}>
      <ChatSendToChatProvider value={sendToChat}>
        <ChatMarkdown
          chatId="c1"
          folder="/work/project"
          source={["```visual", payload, "```"].join("\n")}
          onOpen={vi.fn()}
        />
      </ChatSendToChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(screen.getByRole("button", { name: "Send to Chat" }));
  expect(sendToChat).toHaveBeenCalledExactlyOnceWith(
    "Check the 4 modified files.",
    "Diff Summary",
  );
});
