// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { ChatClientContext } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { NEW_CHAT, clearQuotes, useQuotes } from "@/features/chats/quotes";
import { chatSource } from "@/features/chats/quotes";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

beforeAll(async () => {
  await preloadAllLazyViews();
});

afterEach(() => {
  cleanup();
  clearQuotes(NEW_CHAT);
  clearQuotes("linked");
});

function Quotes({ id }: { id: string }) {
  const { quotes } = useQuotes(id);
  return (
    <output aria-label={`Quotes in ${id}`}>
      {quotes.map((quote) => `${quote.source}: ${quote.text}`).join("|")}
    </output>
  );
}

function selectText(node: Node) {
  const range = document.createRange();
  range.selectNodeContents(node);
  const selection = document.getSelection();
  selection?.removeAllRanges();
  selection?.addRange(range);
}

test("⌘L on selected rendered text offers linked Chats first and quotes the text into the one picked", async () => {
  const ticket = {
    kind: "ticket" as const,
    id: "t1",
    reference: "T-KQ12",
    title: "Login",
    status: "Todo",
  };
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "recent", title: "Recent work" }),
        updated_at: "2026-11-10T09:50:00Z",
      },
      {
        chat: chatState({ id: "linked", title: "Lockout", links: [ticket] }),
        updated_at: "2026-11-10T09:00:00Z",
      },
    ],
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <div
          {...chatSource("T-KQ12 · Description", { kind: "ticket", id: "t1" })}
        >
          <p>Lock the account after five tries.</p>
        </div>
        <Quotes id="linked" />
      </ChatProvider>
    </ChatClientContext>,
  );
  act(() => selectText(screen.getByText("Lock the account after five tries.")));
  fireEvent.keyDown(document, { key: "l", metaKey: true });
  await screen.findAllByRole("menuitem");
  await waitFor(() =>
    expect(
      screen.getAllByRole("menuitem").map((item) => item.textContent),
    ).toEqual(["LockoutIdle", "Recent workIdle", "New Chat"]),
  );
  fireEvent.click(screen.getByRole("menuitem", { name: /^Lockout/ }));
  expect(
    screen.getByRole("status", { name: "Quotes in linked" }).textContent,
  ).toBe("T-KQ12 · Description: Lock the account after five tries.");
});

test("a triple-clicked last paragraph, whose selection ends at the next block, still offers Add to chat", async () => {
  const client = createMockChatClient({ chats: [] });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <div
          {...chatSource("T-KQ12 · Description", { kind: "ticket", id: "t1" })}
        >
          <p>Lock the account after five tries.</p>
        </div>
        <section>
          <p>Subtickets</p>
        </section>
        <Quotes id={NEW_CHAT} />
      </ChatProvider>
    </ChatClientContext>,
  );
  // WebKit selects a paragraph up to offset 0 of the block after it.
  act(() => {
    const range = document.createRange();
    range.setStart(
      screen.getByText("Lock the account after five tries.").firstChild!,
      0,
    );
    range.setEnd(screen.getByText("Subtickets"), 0);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  });
  fireEvent.keyDown(document, { key: "l", metaKey: true });
  fireEvent.click(await screen.findByRole("menuitem", { name: "New Chat" }));
  expect(
    screen.getByRole("status", { name: `Quotes in ${NEW_CHAT}` }).textContent,
  ).toBe("T-KQ12 · Description: Lock the account after five tries.");
});

test("a selection running past the source into other text is not offered", async () => {
  const client = createMockChatClient({ chats: [] });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <div
          {...chatSource("T-KQ12 · Description", { kind: "ticket", id: "t1" })}
        >
          <p>Lock the account after five tries.</p>
        </div>
        <p>Subtickets</p>
      </ChatProvider>
    </ChatClientContext>,
  );
  act(() => {
    const range = document.createRange();
    range.setStart(
      screen.getByText("Lock the account after five tries.").firstChild!,
      0,
    );
    range.setEnd(screen.getByText("Subtickets").firstChild!, 4);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  });
  fireEvent.keyDown(document, { key: "l", metaKey: true });
  expect(screen.queryByRole("menuitem")).toBeNull();
});

test("LIVE-19: ⌘L with nothing selected says to select text first", async () => {
  const client = createMockChatClient({ chats: [] });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <div
          {...chatSource("T-KQ12 · Description", { kind: "ticket", id: "t1" })}
        >
          <p>Lock the account after five tries.</p>
        </div>
      </ChatProvider>
    </ChatClientContext>,
  );
  act(() => document.getSelection()?.removeAllRanges());
  await waitFor(() => {
    fireEvent.keyDown(document, { key: "l", metaKey: true });
    expect(document.querySelector(".add-to-chat-hint")?.textContent).toBe(
      "Select text to add it to a Chat",
    );
  });
});

test("REG-01: a working Chat's menu row keeps its spinner", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "busy", title: "Busy", activity: "working" }),
        updated_at: "2026-11-10T09:50:00Z",
      },
      {
        chat: chatState({ id: "quiet", title: "Quiet" }),
        updated_at: "2026-11-10T09:00:00Z",
      },
    ],
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <div {...chatSource("Notes", { kind: "ticket", id: "t1" })}>
          <p>Lock the account after five tries.</p>
        </div>
      </ChatProvider>
    </ChatClientContext>,
  );
  act(() => selectText(screen.getByText("Lock the account after five tries.")));
  fireEvent.keyDown(document, { key: "l", metaKey: true });
  await screen.findAllByRole("menuitem");
  const row = (name: RegExp) => screen.getByRole("menuitem", { name });
  await waitFor(() =>
    expect(row(/^Busy/).querySelector(".ui-spin")).not.toBeNull(),
  );
  expect(row(/^Quiet/).querySelector(".ui-spin")).toBeNull();
});

test("the floating selection bar renders a compact button with a subtle mono shortcut hint", async () => {
  vi.useFakeTimers();
  try {
    const client = createMockChatClient({ chats: [] });
    render(
      <ChatClientContext value={client}>
        <ChatProvider>
          <div {...chatSource("Notes", { kind: "ticket", id: "t1" })}>
            <p>Lock the account after five tries.</p>
          </div>
        </ChatProvider>
      </ChatClientContext>,
    );
    act(() => {
      selectText(screen.getByText("Lock the account after five tries."));
      document.dispatchEvent(new Event("selectionchange"));
      vi.advanceTimersByTime(300);
    });
    const button = screen.getByRole("button", { name: "Add to chat" });
    expect(button.getAttribute("data-size")).toBe("compact");
    const hint = button.querySelector('[data-slot="button-key-hint"]');
    expect(hint).not.toBeNull();
    expect(hint?.getAttribute("aria-hidden")).toBe("true");
    expect(hint?.textContent).toMatch(/⌘L|Ctrl\+L/);
  } finally {
    vi.useRealTimers();
  }
});

test("the Add to chat bar steps aside while a right-click menu is open and returns when it closes", async () => {
  const css = readFileSync(join(__dirname, "ticket-chats.css"), "utf8");
  const style = document.createElement("style");
  style.textContent = css;
  document.head.append(style);
  const client = createMockChatClient({ chats: [] });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <div
          {...chatSource("T-KQ12 · Description", { kind: "ticket", id: "t1" })}
        >
          <p>Lock the account after five tries.</p>
        </div>
        <ContextMenuTarget label="T-KQ12 actions" menu={() => null}>
          <button type="button">T-KQ12</button>
        </ContextMenuTarget>
      </ChatProvider>
    </ChatClientContext>,
  );
  act(() => selectText(screen.getByText("Lock the account after five tries.")));
  await waitFor(() =>
    expect(document.querySelector(".add-to-chat-bar")).toBeTruthy(),
  );
  const bar = () => document.querySelector(".add-to-chat-bar")!;
  expect(getComputedStyle(bar()).opacity).not.toBe("0");

  fireEvent.contextMenu(screen.getByRole("button", { name: "T-KQ12" }));
  expect(document.body.dataset.ctxOpen).toBe("");
  expect(getComputedStyle(bar()).opacity).toBe("0");
  expect(getComputedStyle(bar()).pointerEvents).toBe("none");

  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  expect(document.body.dataset.ctxOpen).toBeUndefined();
  expect(getComputedStyle(bar()).opacity).not.toBe("0");
  style.remove();
});
