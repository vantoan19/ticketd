import { useContext, useEffect, useState } from "react";
import {
  ArrowUpRight,
  FileText,
  Link2,
  MessageSquareText,
  Pencil,
  Unlink,
  X,
} from "lucide-react";
import {
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
} from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useCopyText } from "@/components/ui/use-copy-text";
import { documentLinkMarkdown } from "@/features/documents/document-link";
import { IconButton } from "@/components/ui/icon-button";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip } from "@/components/ui/tooltip";
import { documents, type DocumentLink } from "@/features/documents/api";
import { DocumentNavigation } from "@/features/documents/navigation";
import { FileCard } from "@/features/attachments/FileCard";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { relativeDateTime } from "@/lib/format";
import { actorAction } from "./record-origin";
import { DocumentPage } from "./DocumentPage";

function documentCaption(link: DocumentLink) {
  const origin = link.explicit
    ? "Linked"
    : link.activity_id
      ? "In an update"
      : "In the description";
  return link.target_trashed ? `${origin} · In Trash` : origin;
}

/**
 * A Document in the ticket's Files: the same card as a file (or a compact row
 * in List view), its title for the name, its first page as paper in the frame
 * and a caption naming where it comes from ("Document · Linked", "Document ·
 * In the description"), with one action revealed on hover: Remove, Edit the
 * description, or Go to the update that mentions it.
 */
export function DocumentRow({
  link,
  readOnly,
  canEditDescription,
  onUnlink,
  onOpenUpdate,
  onPreview,
  ticketReference,
  cardWidth,
  view = "grid",
}: {
  link: DocumentLink;
  readOnly: boolean;
  canEditDescription: boolean;
  onUnlink: () => void;
  onOpenUpdate?: ((activityId: string) => void) | undefined;
  onPreview?: ((link: DocumentLink) => void) | undefined;
  ticketReference: string;
  cardWidth: number;
  view?: "grid" | "list";
}) {
  const openDocument = useContext(DocumentNavigation);
  const copy = useCopyText();
  const [ref, near] = useNearViewport<HTMLDivElement>();
  const caption = documentCaption(link);
  const originMeta = [
    link.origin?.source_label,
    actorAction("Authored", link.origin) ??
      (link.target_created_at
        ? `Created ${relativeDateTime(link.target_created_at)}`
        : null),
    actorAction("Linked", link.link_origin),
  ]
    .filter(Boolean)
    .join(" · ");

  function editDescription() {
    window.dispatchEvent(
      new CustomEvent("ticketd:edit-description", {
        detail: { reference: ticketReference, documentId: link.target_id },
      }),
    );
  }
  function open() {
    if (openDocument) openDocument(link.target_id);
    else onPreview?.(link);
  }
  const action = link.explicit ? (
    readOnly ? null : (
      <IconButton
        label={`Remove ${link.target_label}`}
        tooltipSide="top"
        onClick={onUnlink}
      >
        <X aria-hidden="true" />
      </IconButton>
    )
  ) : link.activity_id ? (
    <IconButton
      label="Go to the update"
      tooltipSide="top"
      onClick={() => onOpenUpdate?.(link.activity_id!)}
    >
      <MessageSquareText aria-hidden="true" />
    </IconButton>
  ) : readOnly || !canEditDescription ? null : (
    <IconButton
      label={`Edit description to remove ${link.target_label}`}
      tooltipSide="top"
      onClick={editDescription}
    >
      <Pencil aria-hidden="true" />
    </IconButton>
  );

  const documentMenu = () => (
    <>
      {(openDocument || onPreview) && (
        <ContextMenuItem onSelect={open}>
          <ArrowUpRight aria-hidden />
          Open
          <ContextMenuShortcut>↵</ContextMenuShortcut>
        </ContextMenuItem>
      )}
      <ContextMenuItem
        onSelect={() =>
          copy(
            "Markdown link",
            documentLinkMarkdown(link.target_id, link.target_label),
          )
        }
      >
        <Link2 aria-hidden />
        Copy Markdown link
      </ContextMenuItem>
      {link.explicit && !readOnly && (
        <>
          <ContextMenuSeparator />
          <ContextMenuItem variant="destructive" onSelect={onUnlink}>
            <Unlink aria-hidden />
            Detach from ticket
          </ContextMenuItem>
        </>
      )}
    </>
  );

  if (view === "list") {
    return (
      <ContextMenuTarget
        label={`${link.target_label} actions`}
        ring="row"
        menu={documentMenu}
      >
        <li className="ticket-files-list-item">
          <button
            type="button"
            className="ticket-files-list-row"
            aria-label={link.target_label}
            onClick={open}
          >
            <span className="ticket-files-list-badge">DOC</span>
            <FileText aria-hidden="true" className="ticket-files-list-icon" />
            <Tooltip content={link.target_label} overflowOnly>
              <span className="ticket-files-list-name">
                {link.target_label}
              </span>
            </Tooltip>
            <span className="ticket-files-list-meta">
              Document
              <span className="ticket-files-list-caption"> · {caption}</span>
            </span>
          </button>
          {action && <span className="ticket-files-list-action">{action}</span>}
        </li>
      </ContextMenuTarget>
    );
  }

  return (
    <ContextMenuTarget
      label={`${link.target_label} actions`}
      ring="card"
      menu={documentMenu}
    >
      <li className="file-card-item">
        <FileCard
          ref={ref}
          glyph={<FileText aria-hidden="true" />}
          label="DOC"
          name={link.target_label}
          caption={`Document · ${caption}`}
          meta={originMeta || undefined}
          still={
            <DocumentPage
              id={link.target_id}
              title={link.target_label}
              wanted={near}
            />
          }
          onOpen={open}
          action={action}
          width={cardWidth}
        />
      </li>
    </ContextMenuTarget>
  );
}

/**
 * Concentric Lightbox modal (14px tray -> 4px bezel -> 10px sheet) used to
 * preview a linked Document when DocumentNavigation is unavailable. Esc closes
 * cleanly and restores focus to the card or list row that opened it.
 */
export function DocumentLightbox({
  link,
  onClose,
}: {
  link: DocumentLink | null;
  onClose: () => void;
}) {
  const [loaded, setLoaded] = useState<{
    id: string;
    body: string;
    failure: FailureDescription | null;
  } | null>(null);
  const id = link?.target_id ?? null;

  useEffect(() => {
    if (!id) return;
    let active = true;
    documents
      .show(id)
      .then((doc) => {
        if (active) setLoaded({ id, body: doc.body, failure: null });
      })
      .catch((reason: unknown) => {
        if (active)
          setLoaded({
            id,
            body: "",
            failure: describeFailure(reason, "load the Document"),
          });
      });
    return () => {
      active = false;
    };
  }, [id]);

  const current = id && loaded?.id === id ? loaded : null;
  return (
    <Dialog
      open={Boolean(link)}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      {link && (
        <DialogContent variant="flush" size="md" showCloseButton={false}>
          <div className="ticket-file-lightbox-tray">
            <div className="ticket-file-lightbox-sheet">
              <div className="ticket-file-lightbox-header">
                <span className="ticket-file-lightbox-heading">
                  <span className="ticket-files-list-badge">DOC</span>
                  <span className="ticket-file-lightbox-title">
                    <DialogTitle>{link.target_label}</DialogTitle>
                  </span>
                </span>
                <DialogClose asChild>
                  <IconButton label="Close" size="icon-compact">
                    <X aria-hidden="true" />
                  </IconButton>
                </DialogClose>
              </div>
              <DialogDescription className="sr-only">
                Document preview
              </DialogDescription>
              <div className="ticket-file-lightbox-body q-scroll">
                <div className="ticket-file-lightbox-meta">
                  Document · {documentCaption(link)}
                </div>
                {!current && <Skeleton className="h-24" />}
                {current?.failure && (
                  <FailureAlert size="compact" failure={current.failure} />
                )}
                {current && !current.failure && (
                  <div className="ticket-file-lightbox-content">
                    {current.body.trim() ? (
                      <MarkdownDocument source={current.body} />
                    ) : (
                      <p className="ticket-file-lightbox-empty">
                        Empty document
                      </p>
                    )}
                  </div>
                )}
              </div>
            </div>
          </div>
        </DialogContent>
      )}
    </Dialog>
  );
}
