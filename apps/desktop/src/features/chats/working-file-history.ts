import { useEffect, useMemo, useState } from "react";
import type { ChatClient, TranscriptItem, TurnChanges } from "./client";
import { turnChangesScope } from "./chat-file-tabs";
import { withoutVerbatim } from "@/lib/paths";

function history(items: readonly TranscriptItem[], path: string) {
  const samePath = (candidate: string) =>
    withoutVerbatim(candidate) === withoutVerbatim(path);
  const report = items.findLast(
    (item) =>
      item.kind === "files" &&
      item.files.some(
        (file) =>
          file.confirmed && (samePath(file.path) || samePath(file.open_path)),
      ),
  );
  const file =
    report?.kind === "files" &&
    report.files.find(
      (file) =>
        file.confirmed && (samePath(file.path) || samePath(file.open_path)),
    );
  const read = items.findLast(
    (item) =>
      item.kind === "steps" &&
      item.steps.some(
        (step) =>
          step.kind === "read" &&
          step.state === "done" &&
          step.targets?.some(
            (target) =>
              samePath(target.text) ||
              (file &&
                (target.text === file.path || target.text === file.open_path)),
          ),
      ),
  );
  return {
    readAt: read && Date.parse(read.at),
    change:
      file && report?.kind === "files"
        ? {
            file,
            id: report.id,
            scope: turnChangesScope(report.turn_id, report.owner, report.id),
          }
        : undefined,
  };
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
) {
  const { readAt, change } = useMemo(() => history(items, path), [items, path]);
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
