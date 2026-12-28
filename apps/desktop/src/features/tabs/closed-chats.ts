import { resolveStorage } from "./tabs-storage";

/**
 * The Chats a board's Tabs have closed, so `+` can bring them back. Device-local
 * like the tabs themselves: Chats don't sync.
 */
const PREFIX = "ticketd.tabs-panel.closed-chats.v1:";

/** A Chat tab before its first message. It has no Chat to bring back. */
export const isNewChat = (chatId: string) => chatId.startsWith("new:");

export function closedChats(boardId: string, storage?: Storage): string[] {
  try {
    const raw = resolveStorage(storage)?.getItem(PREFIX + boardId);
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed)
      ? parsed.filter((id): id is string => typeof id === "string")
      : [];
  } catch {
    return [];
  }
}

type TabLike = { kind: string; chatId?: string };
const chatIds = (tabs: readonly TabLike[]) =>
  tabs.flatMap((tab) =>
    tab.kind === "chat" && tab.chatId ? [tab.chatId] : [],
  );

export function rememberClosedChats(
  boardId: string,
  before: readonly TabLike[],
  after: readonly TabLike[],
  storage?: Storage,
): void {
  const open = new Set(chatIds(after));
  const gone = chatIds(before).filter((id) => !open.has(id) && !isNewChat(id));
  const known = closedChats(boardId, storage);
  const next = [
    ...gone,
    ...known.filter((id) => !gone.includes(id) && !open.has(id)),
  ];
  if (next.join() === known.join()) return;
  try {
    resolveStorage(storage)?.setItem(PREFIX + boardId, JSON.stringify(next));
  } catch {
    // Ignore storage failures cleanly.
  }
}
