// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { DraftRecoveryContext } from "@/lib/draft-recovery-context";
import type { Note } from "./api";
import { useNoteEdit } from "./use-note-edit";

afterEach(cleanup);

const note: Note = {
  id: "n1",
  board_id: "spring",
  body: "Wrap the bowls",
  x: 84,
  y: 64,
  width: 240,
  color: null,
  tags: [],
  created_at: "2026-01-01T00:00:00Z",
};
const busy = { code: "failed", message: "database is busy" };

/** A board whose saves wait to be answered, over drafts that outlive it. */
function setup(stored = new Map<string, unknown>()) {
  const recovery = {
    active: true,
    retry: () => {},
    read: <T,>(owner: string) => (stored.get(owner) as T) ?? null,
    put: async (owner: string, payload: unknown) => {
      stored.set(owner, payload);
    },
    flush: async () => {},
    reloadAfterRestore: async () => {},
  };
  const answers: ((saved: boolean) => void)[] = [];
  const later = () => new Promise<boolean>((answer) => answers.push(answer));
  const add = vi.fn<(...args: unknown[]) => Promise<Note | null>>(async () =>
    (await later()) ? note : null,
  );
  const commit = vi.fn(
    async (
      _changes: unknown,
      _saved: unknown,
      refused?: (error: unknown) => boolean,
    ) => {
      const saved = await later();
      if (!saved)
        refused?.(conflict ? { code: "conflict", message: "changed" } : busy);
      return saved;
    },
  );
  let conflict = false;
  const list = [note];
  const board = { list, add, commit, remove: vi.fn(async () => true) };
  const hook = renderHook(() => useNoteEdit("spring", board as never, list), {
    wrapper: ({ children }) => (
      <DraftRecoveryContext value={recovery}>{children}</DraftRecoveryContext>
    ),
  });
  return {
    ...hook,
    add,
    commit,
    stored,
    kept: () => JSON.stringify([...stored.values()]),
    answer: (saved: boolean) => act(async () => answers.shift()!(saved)),
    conflicts: () => (conflict = true),
  };
}

const write = (edit: ReturnType<typeof setup>, text: string) => {
  act(() => edit.result.current.beginAt("spring", 10, 20));
  act(() => edit.result.current.type(text));
};

it("keeps a new note's text until it is saved, and reopens it when it is not", async () => {
  const edit = setup();
  write(edit, "Price the set");
  act(() => void edit.result.current.finish());
  expect(edit.result.current.editing).toBeNull();
  expect(edit.kept()).toContain("Price the set");

  await edit.answer(false);
  await waitFor(() =>
    expect(edit.result.current.editing?.text).toBe("Price the set"),
  );

  act(() => void edit.result.current.finish());
  await edit.answer(true);
  expect(edit.result.current.editing).toBeNull();
  expect(edit.kept()).not.toContain("Price the set");
  // Unchanged text is the same request, so it cannot be saved twice.
  expect(edit.add.mock.calls[0]![3]).toBe(edit.add.mock.calls[1]![3]);
});

it("opens a note again after a restart that cut its save short", async () => {
  const first = setup();
  write(first, "Price the set");
  act(() => void first.result.current.finish());
  first.unmount();
  const next = setup(first.stored);
  await waitFor(() =>
    expect(next.result.current.editing?.text).toBe("Price the set"),
  );
});

it("loses neither note when another is being written as a save fails", async () => {
  const edit = setup();
  write(edit, "First");
  act(() => void edit.result.current.finish());
  write(edit, "Second");

  await edit.answer(false);
  expect(edit.result.current.editing?.text).toBe("Second");
  expect(edit.kept()).toContain("First");

  act(() => void edit.result.current.finish());
  await edit.answer(true);
  await waitFor(() => expect(edit.result.current.editing?.text).toBe("First"));
  expect(edit.kept()).not.toContain("Second");
});

it("keeps changed text when the change fails, and when writing it beside fails", async () => {
  const edit = setup();
  act(() => edit.result.current.begin(note));
  act(() => edit.result.current.type("Wrap the cups"));
  act(() => void edit.result.current.finish());
  await edit.answer(false);
  await waitFor(() =>
    expect(edit.result.current.editing?.text).toBe("Wrap the cups"),
  );

  // The note's text changed elsewhere: it goes beside, and that fails too.
  edit.conflicts();
  act(() => void edit.result.current.finish());
  await edit.answer(false);
  await waitFor(() => expect(edit.add).toHaveBeenCalledTimes(1));
  await edit.answer(false);
  await waitFor(() =>
    expect(edit.result.current.editing?.text).toBe("Wrap the cups"),
  );
});
