// @vitest-environment jsdom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import {
  ChatClientContext,
  type ChatChange,
  type ChatSnapshot,
} from "./client";
import { chatState, createMockChatClient } from "./mock-client";
import { useChat } from "./use-chats";

afterEach(cleanup);

test("a hidden Chat is not drawn as its agent works, and shows the latest in its first frame", async () => {
  const chat = chatState({ id: "c", title: "Before" });
  const snapshot: ChatSnapshot = { chat, items: [], cursor: 0 };
  let change: (change: ChatChange) => void = () => {};
  const client = {
    ...createMockChatClient(),
    openChat: async () => snapshot,
    subscribe: (
      _id: string,
      _cursor: number,
      listener: (change: ChatChange) => void,
    ) => {
      change = listener;
      return () => {};
    },
  };
  const drawn: (string | undefined)[] = [];
  function Title({ shown }: { shown: boolean }) {
    drawn.push(useChat("c", shown).snapshot?.chat.title);
    return null;
  }
  const view = (shown: boolean) => (
    <ChatClientContext value={client}>
      <Title shown={shown} />
    </ChatClientContext>
  );
  const { rerender } = render(view(true));
  await act(async () => {});
  expect(drawn.at(-1)).toBe("Before");

  rerender(view(false));
  drawn.length = 0;
  act(() =>
    change({ kind: "chat", seq: 1, chat: { ...chat, title: "After" } }),
  );
  expect(drawn).toEqual([]);

  rerender(view(true));
  expect(drawn[0]).toBe("After");
});
