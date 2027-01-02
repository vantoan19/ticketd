import { useEffect, useMemo, useState } from "react";
import type {
  ChangedFile,
  ChatClient,
  TranscriptItem,
  TurnChanges,
} from "./client";
import { turnChangesScope } from "./chat-file-tabs";
import { withoutVerbatim } from "@/lib/paths";
import { absolutePath } from "./chat-menu-actions";

function history(
  items: readonly TranscriptItem[],
  path: string,
  folder?: string,
) {
  const key = (name: string) => {
    const full = withoutVerbatim(absolutePath(folder, name));
    const normalized = /^[a-z]:[\\/]/i.test(full)
      ? full.replaceAll("\\", "/")
      : full;
    return normalized
      .split("/")
      .filter((part) => part !== ".")
      .join("/");
  };
  const selected = key(path);
  const samePath = (candidate: string) => key(candidate) === selected;
  let change: { id: string; scope: string; file: ChangedFile } | undefined;
  for (let i = items.length - 1; i >= 0; i--) {
    const item = items[i]!;
    if (item.kind !== "files") continue;
    const file = item.files.find(
      (candidate) =>
        candidate.confirmed &&
        (samePath(candidate.path) || samePath(candidate.open_path)),
    );
    if (file) {
      change = {
        file,
        id: item.id,
        scope: turnChangesScope(item.turn_id, item.owner, item.id),
      };
      break;
    }
  }
  const file = change?.file;
  for (let i = items.length - 1; i >= 0; i--) {
    const item = items[i]!;
    if (item.kind !== "steps") continue;
    for (let j = item.steps.length - 1; j >= 0; j--) {
      const step = item.steps[j]!;
      if (
        step.kind === "read" &&
        step.state === "done" &&
        step.targets?.some(
          ({ text }) =>
            samePath(text) || text === file?.path || text === file?.open_path,
        )
      )
        return { readAt: Date.parse(step.started_at ?? item.at), change };
    }
  }
  return { readAt: undefined, change };
}
type RecordedFile = TurnChanges["files"][number];

// Only decorate lines whose text still matches the recorded addition.
function additions(file: RecordedFile, text: string) {
  const lines = text.split(/\r?\n/);
  const marked = new Set<number>();
  for (const diff of file.diffs) {
    for (const hunk of diff.hunks) {
      let number = hunk.new_start;
      for (const line of hunk.lines) {
        if (line.kind === "remove") continue;
        if (line.kind === "add" && lines[number - 1] === line.text)
          marked.add(number);
        number++;
      }
    }
  }
  return marked;
}

export function useWorkingFileHistory(
  client: ChatClient,
  chatId: string,
  items: readonly TranscriptItem[],
  path: string,
  text: string | undefined,
  folder?: string,
) {
  const { readAt, change } = useMemo(
    () => history(items, path, folder),
    [items, path, folder],
  );
  const id = change?.id;
  const absolute = change?.file.open_path;
  const relative = change?.file.path;
  const hasText = text !== undefined;
  const [record, setRecord] = useState<{ id: string; file: RecordedFile }>();
  useEffect(() => {
    if (!id || !absolute || !relative || !hasText) return;
    let active = true;
    void client.turnChanges(chatId, id).then(
      (changes) => {
        const file = changes.files.find(
          (f) => f.path === relative || f.paths.includes(absolute),
        );
        if (active && file) setRecord({ id, file });
      },
      () => {
        // The recorded change can still be opened to see why it was unavailable.
      },
    );
    return () => {
      active = false;
    };
  }, [client, chatId, id, relative, absolute, hasText]);
  const marked = useMemo(
    () =>
      record && record.id === id && text !== undefined
        ? additions(record.file, text)
        : undefined,
    [record, id, text],
  );
  return { readAt, change, marked };
}
