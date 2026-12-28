import { useEffect, useMemo, useRef, type RefObject } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  KEEP_NOTE,
  SHOW_NOTE,
  type BoardChat,
} from "@/features/chats/board-chat";
import { whiteboardApi } from "@/features/whiteboards/api";
import { failureText } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";

export function useBoardChat(
  boardId: string | undefined,
  chatId: string,
  stage: RefObject<HTMLElement | null>,
) {
  const harness = useRef("");
  const statusLine = useStatusLine();
  const wrote = useWrote();
  const board = useMemo<BoardChat | null>(() => {
    if (!boardId) return null;
    const keep = async (text: string) => {
      const words = text.trim();
      const note = await whiteboardApi.add(
        boardId,
        // A note starts with a capital, wherever in a sentence it was taken.
        words.charAt(0).toUpperCase() + words.slice(1),
        { kind: "free", after: null, view_width: null },
        undefined,
        [],
        harness.current
          ? { author: harness.current, chat_id: chatId }
          : undefined,
      );
      await wrote();
      window.dispatchEvent(
        new CustomEvent(SHOW_NOTE, {
          detail: { boardId, noteId: note.id, kept: note },
        }),
      );
    };
    return {
      boardId,
      opened: (id) => {
        harness.current = id;
      },
      keep: (text) =>
        void keep(text).catch((error: unknown) =>
          statusLine.show({
            message: failureText(error, "save the note"),
            tone: "error",
          }),
        ),
    };
  }, [boardId, chatId, statusLine, wrote]);
  useEffect(() => {
    const node = stage.current;
    if (!node || !board) return;
    const kept = (event: Event) =>
      board.keep((event as CustomEvent<string>).detail);
    node.addEventListener(KEEP_NOTE, kept);
    return () => node.removeEventListener(KEEP_NOTE, kept);
  }, [board, stage]);
  return board;
}
