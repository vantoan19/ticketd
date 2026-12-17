import { useStatusLine } from "@/components/ui/use-status-line";
import { attachments, type Attachment } from "@/lib/api/attachments";
import { describeFailure } from "@/lib/api/describe-failure";
import { writeClipboard } from "@/lib/clipboard";

/**
 * Copy link and Export file for a stored file, wherever its menu is: the
 * library row and a ticket's card say the same on the status line.
 */
export function useFileActions() {
  const statusLine = useStatusLine();
  function exportFile(file: Attachment) {
    attachments.export(file).catch((reason: unknown) => {
      const failure = describeFailure(reason, "export the file");
      statusLine.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        ...(failure.action === "retry" && {
          action: { label: "Retry", run: () => exportFile(file) },
        }),
      });
    });
  }
  function copyLink(file: Attachment) {
    void writeClipboard(
      attachments
        .workspaceId()
        .then((workspace) => `<ticketd://attachment/${workspace}/${file.id}>`),
    ).then((failure) =>
      statusLine.show(
        failure
          ? { tone: "error", message: `Could not copy the link: ${failure}` }
          : { message: "Copied the link" },
      ),
    );
  }
  return { copyLink, exportFile };
}
