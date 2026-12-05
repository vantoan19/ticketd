import { useCopy } from "@/components/ui/use-copy";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { workspaceClient } from "@/lib/api/workspace";
import { fileManagerName } from "@/lib/platform";

/**
 * Copy and Show in Finder for the Chat right-click menus. It lives in the
 * record that owns the menu, which outlives the menu's rows, so a result still
 * reaches the status line after the menu closes.
 */
export function useChatMenuActions() {
  const statusLine = useStatusLine();
  const { copy } = useCopy();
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
    async reveal(path: string) {
      try {
        await workspaceClient.reveal(path);
      } catch (reason) {
        const failure = describeFailure(
          reason,
          `show the file in ${fileManagerName()}`,
        );
        statusLine.show({ message: failure.title, tone: "error" });
      }
    },
  };
}

export type ChatMenuActions = ReturnType<typeof useChatMenuActions>;

const ABSOLUTE = /^(?:[/\\~]|[A-Za-z]:[\\/])/;

/** A path the file manager can reveal: relative paths are the Chat's folder's. */
export function absolutePath(folder: string | undefined, path: string) {
  if (ABSOLUTE.test(path) || !folder) return path;
  return `${folder.replace(/[\\/]$/, "")}/${path}`;
}
