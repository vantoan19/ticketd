import { useEffect, useMemo, useRef, type RefObject } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  KEEP_NOTE,
  SHOW_NOTE,
  type BoardChat,
} from "@/features/chats/board-chat";
import { whiteboardApi, type Note } from "@/features/whiteboards/api";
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
    const show = (noteId: string | string[], kept?: Note) =>
      void window.dispatchEvent(
        new CustomEvent(SHOW_NOTE, { detail: { boardId, noteId, kept } }),
      );
    const keep = async (text: string) => {
      const note = await whiteboardApi.add(
        boardId,
        text.trim(),
        { kind: "free", after: null, view_width: null },
        undefined,
        [],
        harness.current
          ? { author: harness.current, chat_id: chatId }
          : undefined,
      );
      await wrote();
      show(note.id, note);
    };
    return {
      boardId,
      show: (noteId) => show(noteId),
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
