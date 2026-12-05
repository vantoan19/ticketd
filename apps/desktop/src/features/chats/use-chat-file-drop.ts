import {
  useEffect,
  useEffectEvent,
  useState,
  type DragEvent,
  type RefObject,
} from "react";
import {
  nativeDropPoint,
  useNativeFileDrop,
} from "@/features/attachments/use-native-file-drop";
import type { ChatClient, DroppedChatFiles } from "./client";
import type { ComposerDraft } from "./drafts";

const ignoreNativePaths = () => {};

export function useChatFileDrop(
  pane: RefObject<HTMLElement | null>,
  enabled: boolean,
  client: ChatClient,
  draft: ComposerDraft,
) {
  const [over, setOver] = useState(false);
  const failure = useNativeFileDrop(pane, enabled, ignoreNativePaths, (over) =>
    setOver(over && !draft.locked()),
  );
  const receive = useEffectEvent(
    ({ id, names, position }: DroppedChatFiles) => {
      if (enabled && !draft.locked() && nativeDropPoint(pane.current, position))
        draft.attachments.addDropped(names, (index) =>
          client.captureDroppedFile(id, index),
        );
    },
  );
  useEffect(() => {
    if (!enabled || !("__TAURI_INTERNALS__" in window)) return;
    return client.onDroppedFiles((batch) => receive(batch));
  }, [client, enabled]);

  const inside = (event: DragEvent<HTMLElement>) =>
    event.target instanceof Node && event.currentTarget.contains(event.target);
  const files = (event: DragEvent<HTMLElement>) =>
    inside(event) && event.dataTransfer.types.includes("Files");
  return {
    over: enabled && over,
    failure: enabled ? failure : "",
    props: {
      onDragOver(event: DragEvent<HTMLElement>) {
        if (!files(event)) return;
        // The browser must not replace the Chat with the dropped file.
        event.preventDefault();
        const allow = enabled && !draft.locked();
        event.dataTransfer.dropEffect = allow ? "copy" : "none";
        setOver(allow);
      },
      onDragLeave(event: DragEvent<HTMLElement>) {
        if (!inside(event)) return;
        if (
          !(event.relatedTarget instanceof Node) ||
          !event.currentTarget.contains(event.relatedTarget)
        )
          setOver(false);
      },
      onDrop(event: DragEvent<HTMLElement>) {
        if (
          !inside(event) ||
          (!files(event) && event.dataTransfer.files.length === 0)
        )
          return;
        event.preventDefault();
        setOver(false);
        if (enabled && !draft.locked())
          draft.attachments.add(Array.from(event.dataTransfer.files));
      },
    },
  };
}
