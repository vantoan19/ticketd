import { useCopy } from "@/components/ui/use-copy";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatClient, type LinkedRecord } from "@/features/chats/client";
import { useContext } from "react";
import { ChatFilesContext } from "./files";
import { documentLinkMarkdown } from "@/features/documents/document-link";
import { describeFailure } from "@/lib/api/describe-failure";
import { workspaceClient } from "@/lib/api/workspace";
import { fileManagerName } from "@/lib/platform";

/**
 * Copy and Show in Finder for the Chat right-click menus. It lives in the
 * record that owns the menu, which outlives the menu's rows, so a result still
 * reaches the status line after the menu closes.
 */
export function useChatMenuActions(ownerChatId?: string) {
  const statusLine = useStatusLine();
  const client = useChatClient();
  const context = useContext(ChatFilesContext);
  const chatId = ownerChatId ?? context.chatId;
  const { copy } = useCopy();
  async function reveal(path: string, file = false) {
    try {
      if (file && chatId) await client.openFile(chatId, path, true);
      else await workspaceClient.reveal(path);
    } catch (reason) {
      const failure = describeFailure(
        reason,
        `show the file in ${fileManagerName()}`,
      );
      statusLine.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        ...(failure.action === "retry" && {
          action: { label: "Retry", run: () => void reveal(path, file) },
        }),
      });
    }
  }
  return {
    async copy(label: string, text: string) {
      const copied = await copy(label, text);
      statusLine.show(
        copied
          ? { message: `Copied ${label.toLowerCase()}` }
          : {
              message: `Couldn't copy ${label.toLowerCase()}`,
              tone: "error",
            },
      );
    },
    reveal,
  };
}

export type ChatMenuActions = ReturnType<typeof useChatMenuActions>;

const ABSOLUTE = /^(?:[/\\~]|[A-Za-z]:[\\/])/;

/** A path the file manager can reveal: relative paths are the Chat's folder's. */
export function absolutePath(folder: string | undefined, path: string) {
  if (ABSOLUTE.test(path) || !folder) return path;
  return `${folder.replace(/[\\/]$/, "")}/${path}`;
}

/** Markdown link for a Chat's linked record, shared by rail rows and link chips. */
export function linkedRecordMarkdown(record: LinkedRecord): string | undefined {
  switch (record.kind) {
    case "ticket":
      return `[${record.reference} ${record.title.replace(/[[\]]/g, "")}](ticketd://ticket/${record.reference})`;
    case "document":
      return documentLinkMarkdown(record.id, record.title);
    case "plan":
      return `[${record.title.replace(/[[\]]/g, "")}](ticketd://plan/${record.id})`;
    case "project":
      return undefined;
  }
}
