import { useMemo, useState } from "react";
import { failureText } from "@/lib/api/describe-failure";
import { useRead } from "@/lib/workspace-reads";
import { boardGroupsRead, whiteboardApi, type Note } from "./api";
import type { Tool } from "./BoardChrome";
import type { useBoardNotes } from "./use-board-notes";
import type { useUndo } from "./use-undo";

/**
 * What the person does with a board's groups and connectors, each one step to
 * undo.
 */
export function useArrangement({
  boardId,
  changes,
  undo,
  wrote,
  fail,
  selection,
  tool,
  setTool,
}: {
  boardId: string;
  changes: ReturnType<typeof useBoardNotes>;
  undo: ReturnType<typeof useUndo>;
  wrote: () => Promise<void>;
  fail: (message: string) => void;
  selection: ReadonlySet<string>;
  tool: Tool;
  setTool: (tool: Tool) => void;
}) {
  const read = useRead(boardGroupsRead, boardId);
  const groups = useMemo(() => read.value ?? [], [read.value]);
  const list = changes.list;
  const [naming, setNaming] = useState<string | null>(null);

  const save = async (what: string, work: () => Promise<void>) => {
    try {
      await work();
      await wrote();
    } catch (error) {
      fail(failureText(error, what));
    }
  };
  const connects = (from: string, to: string) =>
    list.find((note) => note.id === from)?.connects?.includes(to) ?? false;
  const set = async (from: string, to: string, connected: boolean) => {
    await whiteboardApi.connect(from, to, connected);
    undo.did({ kind: "connect", from, to, connected }, boardId);
  };
  /** A connector drawn from one note to another, where there is none yet. */
  const connect = (from: string, to: string) => {
    setTool("select");
    if (!connects(from, to))
      void save("connect the notes", () => set(from, to, true));
  };
  const [first, second] = selection.size === 2 ? [...selection] : [];
  const linked = Boolean(
    first && second && (connects(first, second) || connects(second, first)),
  );
  /** L and the bar: two selected notes, or else the connect tool. */
  const toggle = () => {
    if (!first || !second) return setTool("link");
    void save("change the connector", async () => {
      if (!linked) return set(first, second, true);
      if (connects(first, second)) await set(first, second, false);
      if (connects(second, first)) await set(second, first, false);
    });
  };

  /** Puts `ids` in a new group, then asks for its name. */
  const make = (ids: readonly string[]) => {
    setTool("select");
    void save("group the notes", async () => {
      const before = list
        .filter((note) => ids.includes(note.id))
        .map((note) => ({ id: note.id, group: note.group ?? "" }));
      const made = await whiteboardApi.group([...ids]);
      undo.did(
        {
          kind: "change",
          before,
          after: before.map(({ id }) => ({ id, group: made.id })),
        },
        boardId,
      );
      setNaming(made.id);
    });
  };
  /** ⌘G and the Group buttons: the selection, or else the group tool. */
  const group = () => {
    if (selection.size < 2)
      return setTool(tool === "group" ? "select" : "group");
    make([...selection]);
  };
  const members = (id: string): Note[] =>
    list.filter((note) => note.group === id);
  const ungroup = (id: string) =>
    changes.commit(members(id).map((note) => ({ id: note.id, group: "" })));
  /** The name as typed; an empty one keeps the name it had. */
  const named = (id: string, text: string) => {
    setNaming(null);
    const after = text.trim();
    const before = groups.find((item) => item.id === id)?.name ?? "New group";
    if (!after || after === before) return;
    void save("rename the group", async () => {
      await whiteboardApi.renameGroup(boardId, id, after);
      undo.did({ kind: "rename-group", boardId, id, before, after }, boardId);
    });
  };

  return {
    groups,
    linked,
    connect,
    toggle,
    make,
    group,
    members,
    ungroup,
    naming,
    rename: setNaming,
    named,
  };
}
