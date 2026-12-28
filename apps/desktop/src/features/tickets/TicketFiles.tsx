import { useSaveAsArtifact } from "@/features/artifacts/save-as-artifact";
import {
  useCallback,
  useId,
  useMemo,
  useState,
  type CSSProperties,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { SectionHeader } from "@/components/ui/section-header";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import type { DocumentLink } from "@/features/documents/api";
import { useMainObjectAttachmentOpener } from "@/features/tabs";
import type { Attachment } from "@/lib/api/attachments";
import { useOpenTicket } from "./open-ticket";
import { DocumentPicker } from "./DocumentPicker";
import { useFileActions } from "@/features/attachments/use-file-actions";
import { AttachmentDialogs, AttachmentListRows } from "./TicketAttachments";
import { useDetachFile } from "./use-detach-file";
import { useAttachmentItems } from "./use-attachment-items";
import { useTicketAttachments } from "./use-ticket-attachments";
import { DocumentLightbox, DocumentRow } from "./TicketDocuments";
import { useTicketDocuments } from "./use-ticket-documents";
import "./ticket-files.css";

const cardWidth = 184;
const listPreviewLimit = 5;
/** Below this column width a third card is too narrow to read. */
const threeCardWidth = 480;

export type FilesView = "grid" | "list";
export type FileAddRequest = { kind: "file" | "document"; key: number };

/** A compact preview of a ticket's Documents and attachments. */
export function TicketFiles({
  onOpenUpdate,
  canEditDescription = true,
  wide: railed = false,
  hideEmpty = false,
  addRequest,
  addTrigger,
  compact = false,
}: {
  /** In a Tab: plain rows, no view switch, and a quiet + to add. */
  compact?: boolean;
  /** Shows the update that mentions a Document. */
  onOpenUpdate?: (activityId: string) => void;
  canEditDescription?: boolean;
  wide?: boolean;
  hideEmpty?: boolean;
  addRequest?: FileAddRequest | null;
  addTrigger?: HTMLElement | null;
}) {
  const { record: ticket } = useOpenTicket();
  const files = useTicketAttachments();
  const docs = useTicketDocuments();
  const [picker, setPicker] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const [selected, setSelected] = useState<Attachment | null>(null);
  const [previewDoc, setPreviewDoc] = useState<DocumentLink | null>(null);
  const [chosenView, setView] = useState<FilesView>("grid");
  // The compact page has no switch: it is always the list, even if it opened
  // before Details did.
  const view = compact ? "list" : chosenView;
  const [all, setAll] = useState(false);
  const [lastAddRequest, setLastAddRequest] = useState(addRequest);
  const id = useId();
  const gridId = `${id}-grid`;
  const anchor = useMemo(() => ({ current: addTrigger ?? null }), [addTrigger]);
  const readOnly = ticket.trashed;
  if (lastAddRequest !== addRequest) {
    setLastAddRequest(addRequest);
    if (!readOnly && addRequest) {
      setPicker(addRequest.kind === "file");
      setChoosing(addRequest.kind === "document");
    }
  }
  const loaded = files.found !== null && docs.links !== null;
  const total = (files.found?.length ?? 0) + (docs.links?.length ?? 0);
  const failed = files.loadFailure ?? docs.loadFailure;
  const hidden =
    loaded &&
    total === 0 &&
    !failed &&
    !docs.error &&
    !files.error &&
    (readOnly || hideEmpty);
  // A column with room for three cards shows three, with or without the rail.
  const [roomy, setRoomy] = useState(false);
  const measure = useCallback((node: HTMLElement | null) => {
    if (!node || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      // A hidden page reports no width; keep the last real one.
      const width = entry?.contentRect.width;
      if (width) setRoomy(width >= threeCardWidth);
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, []);
  const wide = railed || roomy;
  const limit = view === "list" ? listPreviewLimit : 3;
  const [start, setStart] = useState<"rename" | "replace" | undefined>();
  const openAttachmentInTabs = useMainObjectAttachmentOpener();
  const openFile = (file: Attachment, as?: "rename" | "replace") => {
    files.setError(null);
    if (!as && openAttachmentInTabs) {
      openAttachmentInTabs(file);
      return;
    }
    setStart(as);
    setSelected(file);
  };
  const fileFocus = () => document.getElementById(id) ?? addTrigger ?? null;
  const { copyLink, exportFile } = useFileActions();
  const saveAsArtifact = useSaveAsArtifact();
  const detaching = useDetachFile({
    ticket,
    state: files,
    onDetached: () => setSelected(null),
    fallbackFocus: fileFocus,
  });
  const attachedFiles = files.found ?? [];
  const docLinks = docs.links ?? [];
  const attachmentActions = (file: Attachment) => ({
    onOpen: () => openFile(file),
    rename: () => openFile(file, "rename"),
    ...(!readOnly && { replace: () => openFile(file, "replace") }),
    copyLink: () => copyLink(file),
    saveAsArtifact: saveAsArtifact(file),
    ...(file.kind === "local_snapshot" && {
      exportFile: { run: () => exportFile(file) },
    }),
    ...(!readOnly && {
      detach: {
        run: () => void detaching.detach(file),
        disabled: detaching.busy,
      },
    }),
  });
  const hasMore = total > limit;
  const showAll = all && hasMore;
  const visibleDocLinks = showAll ? docLinks : docLinks.slice(0, limit);
  const visibleAttachments = showAll
    ? attachedFiles
    : attachedFiles.slice(0, Math.max(0, limit - visibleDocLinks.length));
  const fileCardItems = useAttachmentItems(
    view === "grid" ? visibleAttachments : [],
    (file) => openFile(file),
    cardWidth,
    attachmentActions,
  );
  const gridItems = [
    ...visibleDocLinks.map((link) => (
      <DocumentRow
        key={link.target_id}
        link={link}
        readOnly={readOnly}
        canEditDescription={canEditDescription}
        ticketReference={ticket.reference}
        onUnlink={() => void docs.unlink(link)}
        onOpenUpdate={onOpenUpdate}
        onPreview={setPreviewDoc}
        cardWidth={cardWidth}
        view="grid"
      />
    )),
    ...fileCardItems,
  ];
  return (
    <>
      {!hidden && (
        <section ref={measure} className="ticket-files" aria-labelledby={id}>
          <SectionHeader
            title="Files"
            titleId={id}
            level={2}
            count={loaded ? total || undefined : undefined}
            variant="compact"
            focusTarget
            actions={
              total > 0 ? (
                <>
                  {!compact && (
                    <SegmentedControl<FilesView>
                      value={view}
                      onValueChange={setView}
                      iconOnly
                      aria-label="Files view"
                      variant="section"
                      options={[
                        {
                          value: "grid",
                          label: "Grid",
                          icon: <DesktopIcon name="LayoutGrid" size={14} />,
                        },
                        {
                          value: "list",
                          label: "List",
                          icon: <DesktopIcon name="List" size={14} />,
                        },
                      ]}
                    />
                  )}
                  {hasMore && (
                    <Button
                      variant="ghost"
                      size="quiet"
                      aria-expanded={showAll}
                      aria-controls={gridId}
                      onClick={() => setAll(!showAll)}
                    >
                      {showAll ? "Show less" : `Show all ${total}`}
                    </Button>
                  )}
                  {!readOnly && (
                    <Button
                      type="button"
                      variant="ghost"
                      size={compact ? "icon-compact" : "quiet"}
                      aria-label="Add files"
                      onClick={() => setPicker(true)}
                    >
                      <DesktopIcon
                        name="Plus"
                        size={compact ? 16 : 14}
                        data-icon="inline-start"
                      />
                      {!compact && "Add"}
                    </Button>
                  )}
                </>
              ) : undefined
            }
          />
          {!loaded && !failed && <Skeleton className="h-8" />}
          {failed && (
            <FailureState
              size="inline"
              failure={failed}
              onRetry={() => {
                files.retry();
                docs.retry();
              }}
            />
          )}
          {total > 0 && (
            <ul
              id={gridId}
              className={
                view === "list"
                  ? "ticket-files-list"
                  : "file-grid ticket-files-grid"
              }
              aria-label="Files"
              data-ticket-files=""
              data-wide={wide || undefined}
              data-view={view}
              data-show-all={showAll || undefined}
              style={
                view === "grid"
                  ? ({
                      "--ticket-file-width": `${cardWidth}px`,
                    } as CSSProperties)
                  : undefined
              }
              onFocus={(event) => {
                if (
                  view === "grid" &&
                  !showAll &&
                  event.target.matches(":focus-visible") &&
                  event.currentTarget.scrollWidth >
                    event.currentTarget.clientWidth
                ) {
                  event.target.scrollIntoView({
                    block: "nearest",
                    inline: "nearest",
                  });
                }
              }}
            >
              {view === "list" ? (
                <>
                  {visibleDocLinks.map((link) => (
                    <DocumentRow
                      key={link.target_id}
                      link={link}
                      readOnly={readOnly}
                      canEditDescription={canEditDescription}
                      ticketReference={ticket.reference}
                      onUnlink={() => void docs.unlink(link)}
                      onOpenUpdate={onOpenUpdate}
                      onPreview={setPreviewDoc}
                      cardWidth={cardWidth}
                      view="list"
                    />
                  ))}
                  <AttachmentListRows
                    files={visibleAttachments}
                    onOpen={(file) => openFile(file)}
                    actionsOf={attachmentActions}
                  />
                </>
              ) : (
                gridItems
              )}
            </ul>
          )}
          {docs.error && <FailureAlert size="compact" failure={docs.error} />}
          {files.error && !selected && (
            <FailureAlert size="compact" failure={files.error} />
          )}
        </section>
      )}
      {addTrigger && !readOnly && (
        <Popover open={choosing} onOpenChange={setChoosing}>
          <PopoverAnchor virtualRef={anchor} />
          <PopoverContent
            align="end"
            variant="list"
            aria-label="Attach a Document"
            onCloseAutoFocus={(event) => {
              if (!addTrigger.isConnected) return;
              event.preventDefault();
              addTrigger.focus({ preventScroll: true });
            }}
          >
            <DocumentPicker
              includeSupport
              exclude={(docs.links ?? []).map((link) => link.target_id)}
              onPick={(picked) => {
                setChoosing(false);
                void docs.add(picked);
              }}
            />
          </PopoverContent>
        </Popover>
      )}
      <DocumentLightbox link={previewDoc} onClose={() => setPreviewDoc(null)} />
      <AttachmentDialogs
        ticket={ticket}
        state={files}
        picker={picker && !readOnly}
        onPickerChange={setPicker}
        selected={selected}
        onSelected={(file) => {
          if (!file) setStart(undefined);
          setSelected(file);
        }}
        start={start}
        fallbackFocus={fileFocus}
      />
    </>
  );
}
