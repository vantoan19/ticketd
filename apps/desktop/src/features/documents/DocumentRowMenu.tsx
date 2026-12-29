import {
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  type ReactElement,
} from "react";
import { createPortal } from "react-dom";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useMarkdownExport } from "@/features/attachments/use-markdown-export";
import { RecordHistory } from "@/features/sync-review/RecordHistory";
import { DocumentActionRows } from "./DocumentActionRows";
import { documents } from "./api";
import { useCopyDocumentLink } from "./use-copy-document-link";

/**
 * A Document list row that opens the Document's shared actions on right-click
 * or Shift+F10 without opening the Document. Trash acts at once with Undo.
 */
export function DocumentRowMenu({
  id,
  heading,
  trashed,
  pinned,
  canTrash,
  canPin = true,
  selected,
  onOpen,
  onOpenGraph,
  onTogglePin,
  onOpenTicket,
  onChanged,
  onFailure,
  children,
}: {
  id: string;
  heading: string;
  /** The row is in the Trash list. */
  trashed: boolean;
  pinned: boolean;
  /** Workflow guides leave through their own reader. */
  canTrash: boolean;
  /** An archived Project's instructions stay as they are. */
  canPin?: boolean;
  selected: boolean;
  onOpen: () => void;
  onOpenGraph?: (() => void) | undefined;
  onTogglePin: () => void;
  onOpenTicket: (reference: string) => void;
  /** Something moved: read the lists again. */
  onChanged: () => void;
  onFailure: (action: string, retry: () => void, reason: unknown) => void;
  children: ReactElement;
}) {
  const statusLine = useStatusLine();
  const copyLink = useCopyDocumentLink();
  const [historyOpen, setHistoryOpen] = useState(false);
  const returnFocus = useRef<HTMLElement | null>(null);
  const exporter = useMarkdownExport({ kind: "document", id }, returnFocus);
  const captureFocus = () => {
    returnFocus.current = document.querySelector<HTMLElement>(
      `[data-document-row="${CSS.escape(id)}"]`,
    );
  };
  const retryExport = useEffectEvent(() => void exporter.run());
  const exportError = exporter.error;
  useEffect(() => {
    if (!exportError) return;
    statusLine.show({
      tone: "error",
      message: `${exportError.title}. ${exportError.sentence}`,
      details: exportError.details,
      ...(exportError.action === "retry" && {
        action: { label: "Retry", run: retryExport },
      }),
    });
  }, [exportError, statusLine]);
  const setTrashed = (next: boolean) => {
    const change = () =>
      documents.setTrashed(id, next, crypto.randomUUID()).then(
        () => {
          onChanged();
          statusLine.show({
            message: next ? "Moved to Trash" : "Restored",
            undo: () =>
              documents
                .setTrashed(id, !next, crypto.randomUUID())
                .then(onChanged),
          });
        },
        (reason: unknown) =>
          onFailure(next ? "move it to Trash" : "restore it", change, reason),
      );
    void change();
  };
  return (
    <>
      <ContextMenuTarget
        label={`${heading} actions`}
        selected={selected}
        menu={() => (
          <DocumentActionRows
            actions={{
              ...(!trashed && { todayId: id }),
              onOpen,
              ...(onOpenGraph && { onOpenGraph }),
              onHistory: () => {
                captureFocus();
                setHistoryOpen(true);
              },
              ...(!trashed && {
                ...(canPin && { pin: { pinned, toggle: onTogglePin } }),
                onCreateTicket: () => {
                  const create = () =>
                    documents
                      .createTicket(id, heading, crypto.randomUUID())
                      .then(
                        (ticket) => onOpenTicket(ticket.reference),
                        (reason: unknown) =>
                          onFailure("create the ticket", create, reason),
                      );
                  void create();
                },
              }),
              onCopyLink: () => copyLink(id, heading),
              onExport: () => {
                captureFocus();
                void exporter.run();
              },
              exportBusy: exporter.busy,
              ...(canTrash && {
                trash: { trashed, toggle: () => setTrashed(!trashed) },
              }),
            }}
          />
        )}
      >
        {children}
      </ContextMenuTarget>
      {typeof document !== "undefined" &&
        createPortal(
          <>
            {exporter.ui}
            {historyOpen && (
              <RecordHistory
                kind="document"
                id={id}
                subtitle={heading}
                returnFocus={returnFocus}
                onClose={() => setHistoryOpen(false)}
                onRestored={onChanged}
              />
            )}
          </>,
          document.body,
        )}
    </>
  );
}
