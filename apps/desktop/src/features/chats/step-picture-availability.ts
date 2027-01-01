import type { ChatClient } from "./client";

type Reader = (ids: ReadonlySet<string> | null) => void;
type Watch = { readers: Set<Reader>; timer?: number };
const watches = new WeakMap<ChatClient, Map<string, Watch>>();
const refreshMs = 1000;

/** Mounted readers share one pending availability check per Chat, without copying any pixels. */
export function watchStepPictures(
  client: ChatClient,
  chatId: string,
  reader: Reader,
) {
  let chats = watches.get(client);
  if (!chats) {
    chats = new Map();
    watches.set(client, chats);
  }
  const existing = chats.get(chatId);
  const watch = existing ?? { readers: new Set<Reader>() };
  watch.readers.add(reader);
  if (!existing) {
    chats.set(chatId, watch);
    const refresh = async () => {
      // An observation belongs only to readers present when it was requested.
      const readers = Array.from(watch.readers);
      const available = await client.listStepPictures(chatId).then(
        (ids) => new Set(ids),
        () => null,
      );
      for (const notify of readers) {
        if (watch.readers.has(notify)) notify(available);
      }
      if (watch.readers.size)
        watch.timer = window.setTimeout(refresh, refreshMs);
    };
    watch.timer = window.setTimeout(refresh, 0);
  }
  return () => {
    if (!watch.readers.delete(reader) || watch.readers.size) return;
    window.clearTimeout(watch.timer);
    chats.delete(chatId);
  };
}
