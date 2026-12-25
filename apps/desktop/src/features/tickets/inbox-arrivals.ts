import { useState } from "react";

const NONE: ReadonlySet<string> = new Set();

type Seen = {
  signature: string;
  keys: ReadonlySet<string>;
  pages: number;
  arrived: ReadonlySet<string>;
};

/**
 * The entries that are new since the last render: a change arriving while the
 * Inbox is open. Nothing is new on the first settled render, nor when the
 * list only grew because "Show more" was pressed, so a page of fifty rows
 * never animates at once.
 */
export function useNewEntries(
  keys: readonly string[],
  settled: boolean,
  pages: number,
): ReadonlySet<string> {
  const [seen, setSeen] = useState<Seen | null>(null);
  const signature = keys.join("\n");
  if (settled && seen?.signature !== signature)
    setSeen({
      signature,
      keys: new Set(keys),
      pages,
      arrived:
        seen && seen.pages === pages
          ? new Set(keys.filter((key) => !seen.keys.has(key)))
          : NONE,
    });
  return seen?.arrived ?? NONE;
}

type Listed = {
  entries: readonly { id: number | string }[];
  waiting: readonly { id: string }[];
  sync: readonly { id: string }[];
};

/** One name for everything that can take a row, whatever its source. */
function rowKeys({ entries, waiting, sync }: Listed): string[] {
  return [
    ...entries.map(({ id }) => `entry:${id}`),
    ...waiting.map(({ id }) => `chat:${id}`),
    ...sync.map(({ id }) => `sync:${id}`),
  ];
}

/**
 * Holds new rows back while the pointer or the focus is in the Inbox, so none
 * moves under the person. Rows that leave still leave at once.
 */
export function useHeldArrivals() {
  const [held, setHeld] = useState<ReadonlySet<string> | null>(null);
  const [pointer, setPointer] = useState(false);
  const [focus, setFocus] = useState(false);
  return {
    held,
    enter(source: "pointer" | "focus") {
      if (source === "pointer") setPointer(true);
      else setFocus(true);
    },
    /**
     * Call on every render with what is listed. The set is taken once the list
     * has been read, also when the pointer or focus came in before that.
     */
    settle(listed: Listed, loaded: boolean) {
      if (loaded && !held && (pointer || focus))
        setHeld(new Set(rowKeys(listed)));
    },
    leave(source: "pointer" | "focus") {
      if (source === "pointer") setPointer(false);
      else setFocus(false);
      if (source === "pointer" ? !focus : !pointer) setHeld(null);
    },
    release() {
      setHeld(null);
    },
  };
}
