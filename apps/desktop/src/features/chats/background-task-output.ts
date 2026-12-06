import { useEffect, useRef, useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type {
  BackgroundTask,
  BackgroundTaskOutput,
  ChatClient,
} from "./client";

const POLL_MS = 1000;
/** The most text kept in memory; a longer log keeps its end and says it is cut. */
export const KEPT_CHARS = 1 << 20;

type Log = {
  text: string;
  next: number;
  size: number;
  truncated: boolean;
  complete: boolean;
};
const EMPTY: Log = {
  text: "",
  next: 0,
  size: 0,
  truncated: false,
  complete: false,
};

/** Fold one read into the log: append what follows, replace after a gap. */
function appendOutput(log: Log, read: BackgroundTaskOutput): Log {
  const continues = read.offset === log.next && log.next > 0;
  const joined = continues ? log.text + read.text : read.text;
  const cut = joined.length > KEPT_CHARS;
  return {
    text: cut ? joined.slice(-KEPT_CHARS) : joined,
    next: read.next_offset,
    size: read.size,
    truncated:
      log.truncated || read.truncated || (log.next > 0 && !continues) || cut,
    complete: read.complete,
  };
}

/**
 * The task's log, read from where the last read ended. While the task runs it asks
 * again every second; once it ends it reads to the end once and stops. A read in
 * flight when the tab closes is dropped.
 */
export function useTaskOutput(
  client: ChatClient,
  chatId: string,
  taskId: string,
  running: boolean,
  source: BackgroundTask["output_source"],
  /** A tab out of sight does not read; it picks up from its cursor when shown. */
  enabled = true,
) {
  const [log, setLog] = useState<Log>(EMPTY);
  const [failure, setFailure] = useState<FailureDescription>();
  const [attempt, setAttempt] = useState(0);
  const cursor = useRef<Log>(EMPTY);
  const seenSource = useRef(source);
  useEffect(() => {
    // Offsets mean different things in stored text and in the file: start over.
    if (seenSource.current !== source) {
      seenSource.current = source;
      cursor.current = EMPTY;
    }
    if (!enabled || source === "none" || cursor.current.complete) return;
    let live = true;
    let timer: number | undefined;
    const poll = () => {
      client
        .backgroundTaskOutput(
          chatId,
          taskId,
          cursor.current.next > 0 ? cursor.current.next : undefined,
        )
        .then(
          (output) => {
            if (!live) return;
            cursor.current = appendOutput(cursor.current, output);
            setLog(cursor.current);
            setFailure(undefined);
            if (running && !output.complete)
              timer = window.setTimeout(poll, POLL_MS);
          },
          (error: unknown) => {
            if (live) setFailure(describeFailure(error, "read the output"));
          },
        );
    };
    poll();
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [client, chatId, taskId, running, source, enabled, attempt]);
  return {
    log,
    failure,
    retry: () => {
      setFailure(undefined);
      setAttempt((a) => a + 1);
    },
  };
}
