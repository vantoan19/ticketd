import { useEffect, useState } from "react";
import { useChatClient, type ChatClient, type StepPicture } from "./client";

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

export function usePictureSource(
  chatId: string,
  picture: StepPicture,
  original: boolean,
) {
  const client = useChatClient();
  const [source, setSource] = useState<string>();
  const [problem, setProblem] = useState<string>();
  const sourceLoss =
    picture.source === "verified_file"
      ? "Original file is missing or can no longer be verified"
      : "Preview expired";
  useEffect(() => {
    if (!picture.width || !picture.height) return;
    let current = true;
    const unavailable = (problem: string) => {
      if (!current) return;
      current = false;
      stop();
      setSource(undefined);
      setProblem(problem);
    };
    const stop = watchStepPictures(client, chatId, (ids) => {
      if (!ids) unavailable("Preview unavailable");
      else if (!ids.has(picture.id)) unavailable(sourceLoss);
    });
    void client.readStepPicture(chatId, picture.id, original).then(
      (bytes) => {
        if (!current) return;
        if (!bytes.length) {
          unavailable(sourceLoss);
          return;
        }
        // Data URLs keep previews in the document without a browser Blob backing file.
        let binary = "";
        for (let offset = 0; offset < bytes.length; offset += 8192)
          binary += String.fromCharCode(
            ...bytes.subarray(offset, offset + 8192),
          );
        setSource(`data:image/png;base64,${btoa(binary)}`);
      },
      () => {
        unavailable("Preview unavailable");
      },
    );
    return () => {
      current = false;
      stop();
    };
  }, [
    client,
    chatId,
    picture.id,
    picture.width,
    picture.height,
    original,
    sourceLoss,
  ]);
  return {
    source,
    sourceLoss,
    problem:
      picture.source === "unverified_file"
        ? "Original file could not be verified"
        : picture.width && picture.height
          ? problem
          : "Preview unavailable",
    failed: (reason = "Preview unavailable") => {
      setSource(undefined);
      setProblem(reason);
    },
  };
}
