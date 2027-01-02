import { failureText } from "@/lib/api/describe-failure";
import { useContext, useState, type CSSProperties } from "react";
import { ChatError } from "@/features/chats/client";
import {
  ChatFilesContext,
  splitPath,
  splitStepPath,
  tailLength,
} from "@/features/chats/files";
import { Tooltip } from "@/components/ui/tooltip";
import {
  openFileLineTarget,
  turnChangesScope,
  turnChangesTarget,
} from "./chat-file-tabs";

/** A path as its muted folder, cut from the start, then its name in ink. */
export function PathText({ path, max }: { path: string; max?: number }) {
  const { folder, name } = splitPath(path, max);
  return (
    <>
      {folder && <span className="chat-path-dir">{folder}</span>}
      {name}
    </>
  );
}

/** A folder or file a step named, in mono, with its full path in the tooltip. */
export function PathCode({
  path,
  nameOnly = false,
}: {
  path: string;
  nameOnly?: boolean;
}) {
  const { folder, name } = splitStepPath(path);
  return (
    <Tooltip content={path}>
      <code className="chat-path">
        {!nameOnly && folder && <span className="chat-path-dir">{folder}</span>}
        {name}
      </code>
    </Tooltip>
  );
}

/**
 * A file a step named, in mono. Shows the file name only while the full path
 * lives in the tooltip and accessible name. Short of room the name truncates in
 * the middle and keeps its end, so the extension stays. A file that is gone is
 * plain text.
 */
export function FileName({
  path,
  onFailed,
  diff,
  toolId,
  turnId,
  owner,
}: {
  /** Relative to the Chat's folder. */
  path: string;
  onFailed: (message: string) => void;
  diff?: boolean;
  toolId?: string | undefined;
  turnId?: string | null | undefined;
  owner?: string | null | undefined;
}) {
  const { open, preview } = useContext(ChatFilesContext);
  const openDiff = diff ? preview : undefined;
  const [gone, setGone] = useState(false);
  const { name } = splitStepPath(path);
  // A name of twelve characters or fewer is never cut; a longer one gives way
  // down to "…" and its tail.
  const split = name.length > 12 ? name.length - tailLength(name) : 0;
  const text = (
    <>
      <span className="chat-file-head">{name.slice(0, split)}</span>
      <span className="chat-file-tail">{name.slice(split)}</span>
    </>
  );
  // The narrowest it gets: "…" before the tail, or the whole of a short name.
  const keep = {
    "--keep": name.length - split + (split > 0 ? 1 : 0),
  } as CSSProperties;
  if ((!open && !preview) || gone)
    return (
      <Tooltip content={path}>
        <code className="chat-file-name" style={keep}>
          {text}
        </code>
      </Tooltip>
    );
  return (
    <Tooltip content={path}>
      <button
        type="button"
        className="chat-file-name"
        style={keep}
        aria-label={`Open ${path}`}
        onClick={(event) => {
          if (openDiff) {
            openDiff(
              toolId !== undefined
                ? turnChangesTarget(
                    toolId,
                    turnChangesScope(turnId, owner, toolId),
                    path,
                  )
                : { kind: "diff", title: name, path },
              event.currentTarget,
            );
            return;
          }
          if (preview) {
            openFileLineTarget(
              path,
              undefined,
              preview,
              event.currentTarget,
              event.nativeEvent,
            );
            return;
          }
          void open?.(path).then(
            () => onFailed(""),
            (reason: unknown) => {
              if (reason instanceof ChatError && reason.code === "gone") {
                setGone(true);
                onFailed(`${name} is no longer in this folder.`);
              } else onFailed(failureText(reason, `open ${name}`));
            },
          );
        }}
      >
        {text}
      </button>
    </Tooltip>
  );
}
