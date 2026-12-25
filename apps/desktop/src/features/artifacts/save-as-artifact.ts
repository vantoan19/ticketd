import { createContext, useContext } from "react";
import type { Attachment } from "@/lib/api/attachments";

/** Opens "Save as Artifact" for one File; the app provides it. */
export const SaveAsArtifactContext = createContext<
  ((fileId: string) => void) | null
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
        () => void setTimeout(() => save(file.id), 0)
      : undefined;
}
