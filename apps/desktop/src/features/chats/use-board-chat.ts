import { useEffect, useMemo, type RefObject } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  KEEP_NOTE,
  SHOW_NOTE,
  type BoardChat,
} from "@/features/chats/board-chat";
import { useChatClient } from "@/features/chats/client";
import { whiteboardApi } from "@/features/whiteboards/api";
import { failureText } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";

export function useBoardChat(
  boardId: string | undefined,
  chatId: string,
  stage: RefObject<HTMLElement | null>,
) {
  const client = useChatClient();
  const statusLine = useStatusLine();
  const wrote = useWrote();
  const board = useMemo<BoardChat | null>(() => {
    if (!boardId) return null;
    const show = (noteId: string) =>
      void window.dispatchEvent(
        new CustomEvent(SHOW_NOTE, { detail: { boardId, noteId } }),
      );
    const keep = async (text: string) => {
      const chats = await client.listChats("active");
      const chat = chats.find((each) => each.id === chatId);
      const note = await whiteboardApi.add(
        boardId,
        text.trim(),
        { kind: "free", after: null, view_width: null },
        undefined,
        [],
        chat?.harness_id
          ? { author: chat.harness_id, chat_id: chatId }
          : undefined,
      );
      await wrote();
      show(note.id);
    };
    return {
      show,
      keep: (text) =>
        void keep(text).catch((error: unknown) =>
          statusLine.show({
            message: failureText(error, "save the note"),
            tone: "error",
          }),
        ),
    };
  }, [boardId, chatId, client, statusLine, wrote]);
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
