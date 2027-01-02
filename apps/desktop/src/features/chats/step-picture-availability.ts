import { useEffect, useState } from "react";
import {
  useChatClient,
  type ChatClient,
  type StepPicture,
  type StepPictureAvailability,
} from "./client";

type Loss = Exclude<StepPictureAvailability, string>["status"];
type Reader = (
  ids: ReadonlySet<string> | null,
  losses: ReadonlyMap<string, Loss>,
) => void;
const removed = "File no longer available";
const unavailableTitle = "Preview unavailable";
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
      const entries = await client.listStepPictures(chatId).catch(() => null);
      const available = entries && new Set<string>();
      const losses = new Map<string, Loss>();
      for (const entry of entries ?? []) {
        if (typeof entry === "string") available?.add(entry);
        else losses.set(entry.id, entry.status);
      }
      for (const notify of readers) {
        if (watch.readers.has(notify)) notify(available, losses);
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
    picture.source === "verified_file" ? unavailableTitle : "Preview expired";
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
    const stop = watchStepPictures(client, chatId, (ids, losses) => {
      if (!ids) {
        unavailable(unavailableTitle);
      } else if (!ids.has(picture.id)) {
        const loss = losses.get(picture.id);
        if (loss === "gone") unavailable(removed);
        else if (loss === "changed") unavailable("The original file changed");
        else unavailable(sourceLoss);
      }
    });
    void client.readStepPicture(chatId, picture.id, original).then(
      (bytes) => {
        if (!current) return;
        if (!bytes.length) {
          // The shared availability check carries the reason for local source loss.
          if (picture.source !== "verified_file") unavailable(sourceLoss);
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
        unavailable(unavailableTitle);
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
    picture.source,
    sourceLoss,
  ]);
  return {
    source,
    problem: picture.width && picture.height ? problem : unavailableTitle,
    description:
      problem === removed
        ? "The original file was removed or moved."
        : picture.source === "unverified_file"
          ? "The original file could not be verified."
          : undefined,
    failed: () => {
      setSource(undefined);
      setProblem(unavailableTitle);
    },
  };
}
