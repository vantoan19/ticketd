import { useEffect, useRef, useState } from "react";
import { documents, type Document } from "@/features/documents/api";
import { failureText } from "@/lib/api/describe-failure";

/** Read the live Document before replacing a guide popover with the editor. */
export function useOpenChatGuide(onOpened: (document: Document) => void) {
  const opening = useRef<AbortController | null>(null);
  const [loading, setLoading] = useState(false);
  const [failure, setFailure] = useState("");
  useEffect(() => () => opening.current?.abort(), []);

  function cancel() {
    opening.current?.abort();
    opening.current = null;
    setLoading(false);
    setFailure("");
  }

  async function openGuide(id: string) {
    if (opening.current) return;
    const request = new AbortController();
    opening.current = request;
    setFailure("");
    setLoading(true);
    try {
      const document = await documents.show(id);
      if (request.signal.aborted) return;
      if (document.trashed || document.role?.kind !== "workflow_guide") {
        setFailure("This workflow guide is unavailable.");
        return;
      }
      onOpened(document);
    } catch (reason) {
      if (!request.signal.aborted)
        setFailure(failureText(reason, "open the guide"));
    } finally {
      if (!request.signal.aborted) {
        opening.current = null;
        setLoading(false);
      }
    }
  }

  return { openGuide, cancel, loading, failure };
}
