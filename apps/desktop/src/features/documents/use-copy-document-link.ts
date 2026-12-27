import { useCallback } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { writeClipboard } from "@/lib/clipboard";
import { documentLinkMarkdown } from "./document-link";

/** Copies a Document's Markdown link and says so (or why not) in the status line. */
export function useCopyDocumentLink() {
  const statusLine = useStatusLine();
  return useCallback(
    (id: string, heading: string) =>
      void writeClipboard(documentLinkMarkdown(id, heading)).then((failure) =>
        statusLine.show(
          failure
            ? { message: `Could not copy the link: ${failure}`, tone: "error" }
            : { message: "Copied the Markdown link" },
        ),
      ),
    [statusLine],
  );
}
