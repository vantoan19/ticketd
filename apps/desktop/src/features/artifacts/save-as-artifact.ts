import { createContext, useContext } from "react";
import type {
  ArtifactSource,
  ArtifactView,
  ChatArtifactFile,
} from "@/lib/api/artifacts";
import type { Attachment } from "@/lib/api/attachments";
import { ArtifactChat, useOpenArtifact } from "./chat/artifact-open";

/** Opens "Save as Artifact" for one File; the app provides it. */
export const SaveAsArtifactContext = createContext<
  ((file: Attachment) => void) | null
>(null);

/**
 * The "Save as Artifact…" action of a File's menu on its owner. Only a File
 * ticketd keeps can become one: a link and a removed File have no bytes.
 */
export function useSaveAsArtifact() {
  const save = useContext(SaveAsArtifactContext);
  return (file: Attachment) =>
    save && file.kind === "local_snapshot" && !file.quarantined
      ? // After the menu has closed and given focus back.
        () => void setTimeout(() => save(file), 0)
      : undefined;
}

/** Opens "Save as Artifact" for a private File of a Chat; the app provides it. */
export const SaveChatFileContext = createContext<
  | ((
      source: ChatSource,
      /** Where the saved Artifact shows instead of the Artifacts page. */
      onSaved: (view: ArtifactView) => void,
    ) => void)
  | null
>(null);

type ChatSource = Extract<
  ArtifactSource,
  { kind: "chat_file" | "step_picture" }
>;

/**
 * "Save as Artifact…" for a private File of a Chat: one sent in it, or one in
 * its folder. Saving is what puts a copy in the Workspace.
 */
export function useSaveChatFile() {
  const chatId = useContext(ArtifactChat);
  const save = useContext(SaveChatFileContext);
  const open = useOpenArtifact();
  return (file: ChatArtifactFile) =>
    save && chatId
      ? // After a menu has closed and given focus back.
        () =>
          void setTimeout(
            () =>
              save({ kind: "chat_file", chat_id: chatId, file }, (view) =>
                open({
                  id: view.id,
                  version: view.version_id,
                  title: view.title,
                }),
              ),
            0,
          )
      : undefined;
}
