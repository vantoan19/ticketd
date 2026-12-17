import { useStatusLine } from "@/components/ui/use-status-line";
import { writeClipboard } from "@/lib/clipboard";

/** Copies `text` and says so on the pane's status line, or why it could not. */
export function useCopyText() {
  const statusLine = useStatusLine();
  return (label: string, text: string) =>
    void writeClipboard(text).then((failure) =>
      statusLine.show(
        failure === null
          ? { message: `Copied ${label}` }
          : { message: `Couldn't copy ${label}: ${failure}.`, tone: "error" },
      ),
    );
}
