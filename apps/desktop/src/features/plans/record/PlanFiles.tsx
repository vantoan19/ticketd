import { useSaveAsArtifact } from "@/features/artifacts/save-as-artifact";
import {
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
  type CSSProperties,
  type ReactElement,
  type ReactNode,
} from "react";
import { FileText, MoreHorizontal, Paperclip, Unlink } from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { SectionHeader } from "@/components/ui/section-header";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AttachmentPicker } from "@/features/attachments/AttachmentPicker";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { FileCard } from "@/features/attachments/FileCard";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { DocumentNavigation } from "@/features/documents/navigation";
import { useMainObjectAttachmentOpener } from "@/features/tabs";
import { useInRecordTab } from "@/features/tabs/record-tab-context";
import { DocumentPage } from "@/features/tickets/DocumentPage";
import { useAttachmentItems } from "@/features/tickets/use-attachment-items";
import type { Attachment } from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plansClient, type View } from "@/lib/api/plans";
import {
  PlanDocumentContextMenu,
  PlanDocumentPicker,
  PlanDocumentRows,
} from "../PlanDocuments";
import { PlanRing } from "../PlanProgress";
import { Badge } from "@/components/ui/badge";
import type { PlanViewState } from "../usePlanView";
import "@/features/tickets/ticket-files.css";

const cardWidth = 237;
/** How many cards the section starts with. */
const FIRST_CARDS = 6;
type PlanDocument = View["documents"][number];

/**
 * Files & Documents: the Plan's own. The Spec first, then the Plan's other
 * Documents, then files attached directly to the Plan, as the same 140px cards a
 * ticket shows. Member tickets' files never appear here; they stay in the
 * Tickets rail. "Review N" walks only the Plan's files.
 */
export function PlanFiles({
  view,
  state,
  files,
  folded,
  fileRequest,
  onChanged,
}: {
  view: View;
  state: Pick<PlanViewState, "apply" | "pending">;
  files: Attachment[];
  /** With nothing here the section is not drawn; the add row offers it. */
  folded: boolean;
  fileRequest: number;
  onChanged: () => void;
}) {
  const { id: planId, name: planName, archived } = view.plan;
  const specId = view.plan.spec_document_id;
  const statusLine = useStatusLine();
  const openDocument = useContext(DocumentNavigation);
  const headingId = useId();
  const inTab = useInRecordTab();
  const gridId = `${headingId}-grid`;
  const anchor = useRef<HTMLButtonElement>(null);
  const [picker, setPicker] = useState(false);
  const [linking, setLinking] = useState(false);
  const [selected, setSelected] = useState<Attachment | null>(null);
  const [all, setAll] = useState(false);
  const [error, setError] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [seenFile, setSeenFile] = useState(fileRequest);
  if (seenFile !== fileRequest) {
    setSeenFile(fileRequest);
    setPicker(true);
  }
  const spec = view.documents.find((doc) => doc.id === specId);
  const documents = spec
    ? [spec, ...view.documents.filter((doc) => doc.id !== spec.id)]
    : view.documents;
  const total = documents.length + files.length;
  const openAttachmentInTabs = useMainObjectAttachmentOpener();
  const saveAsArtifact = useSaveAsArtifact();
  const fileItems = useAttachmentItems(
    files,
    (file) => {
      setError(null);
      if (openAttachmentInTabs) {
        openAttachmentInTabs(file);
        return;
      }
      setSelected(file);
    },
    cardWidth,
    (file) => ({ saveAsArtifact: saveAsArtifact(file) }),
  );
  async function detach(file: Attachment) {
    setBusy(true);
    setError(null);
    try {
      await plansClient.setFile(planId, file.id, false);
      setSelected(null);
      onChanged();
      statusLine.show({
        message: `Detached ${file.display_name}`,
        undo: async () => {
          await plansClient.setFile(planId, file.id, true);
          onChanged();
        },
      });
    } catch (reason) {
      setError(describeFailure(reason, "detach the file"));
    } finally {
      setBusy(false);
    }
  }
  const documentCards = [
    ...documents.map((doc) => (
      <PlanDocumentCard
        key={doc.id}
        doc={doc}
        isSpec={doc.id === specId}
        view={view}
        state={state}
        menu={
          !archived && (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <IconButton
                  label={`Actions for ${doc.heading}`}
                  tooltipSide="top"
                  disabled={state.pending}
                >
                  <MoreHorizontal />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <PlanDocumentRows doc={doc} view={view} state={state} />
              </DropdownMenuContent>
            </DropdownMenu>
          )
        }
        onOpen={() => openDocument?.(doc.id, `Back to ${planName}`)}
      />
    )),
  ];
  const hasMore = total > FIRST_CARDS;
  const showAll = all && hasMore;
  // The Spec, two more Documents and the newest files. Either kind fills the six alone.
  const firstDocuments = Math.min(
    documents.length,
    files.length > 0 ? FIRST_CARDS / 2 : FIRST_CARDS,
  );
  const grouped = showAll && documents.length > 0 && files.length > 0;
  return (
    <>
      {!folded && (
        <section
          className="plan-record-section ticket-files"
          aria-labelledby={headingId}
        >
          <SectionHeader
            title={inTab ? "Files" : "Files & Documents"}
            titleId={headingId}
            level={2}
            count={total || undefined}
            focusTarget
            actions={
              <>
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
                {files.length > 0 && (
                  <Button
                    variant="ghost"
                    size="quiet"
                    onClick={() => {
                      setError(null);
                      setSelected(files[0] ?? null);
                    }}
                  >
                    <DesktopIcon
                      name="Play"
                      size={14}
                      data-icon="inline-start"
                    />
                    Review {files.length}
                  </Button>
                )}
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button ref={anchor} variant="ghost" size="quiet">
                      <DesktopIcon
                        name="Plus"
                        size={14}
                        data-icon="inline-start"
                      />
                      Add
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end">
                    <DropdownMenuItem onSelect={() => setPicker(true)}>
                      <Paperclip aria-hidden="true" />
                      File…
                    </DropdownMenuItem>
                    {!archived && (
                      <DropdownMenuItem onSelect={() => setLinking(true)}>
                        <FileText aria-hidden="true" />
                        Document…
                      </DropdownMenuItem>
                    )}
                  </DropdownMenuContent>
                </DropdownMenu>
              </>
            }
          />
          {total > 0 && (
            <PlanFileGrid
              id={gridId}
              showAll={showAll}
              grouped={grouped}
              documents={
                showAll ? documentCards : documentCards.slice(0, firstDocuments)
              }
              files={
                showAll
                  ? fileItems
                  : fileItems.slice(0, FIRST_CARDS - firstDocuments)
              }
            />
          )}
          {error && !selected && (
            <FailureAlert size="compact" failure={error} />
          )}
        </section>
      )}
      <PlanDocumentPicker
        view={view}
        state={state}
        linking={linking && !archived}
        onLinkingChange={setLinking}
        anchor={anchor}
      />
      <AttachmentPicker
        open={picker}
        onOpenChange={setPicker}
        onPick={async (file, requestId) => {
          void requestId;
          await plansClient.setFile(planId, file.id, true);
          onChanged();
        }}
      />
      {selected && (
        <AttachmentPreview
          // One viewer for the whole walk: Previous and Next change `selected`.
          target={{ id: selected.id, initial: selected }}
          browse={{
            files,
            onSelect: (file) => {
              setError(null);
              setSelected(file);
            },
          }}
          onClose={() => setSelected(null)}
          fallbackFocus={() => document.getElementById(headingId)}
          source={{
            content: (
              <>
                <PlanRing name={planName} counts={view.counts} decorative />
                <Badge variant="filled" size="sm">
                  Plan files
                </Badge>
                <span className="truncate">{planName}</span>
              </>
            ),
            note: "Plan-only walk",
          }}
          notice={error && <FailureAlert size="compact" failure={error} />}
          menuItems={
            <DropdownMenuItem
              variant="destructive"
              disabled={busy}
              onSelect={() => void detach(selected)}
            >
              <Unlink aria-hidden="true" />
              Detach from Plan
            </DropdownMenuItem>
          }
        />
      )}
    </>
  );
}

/**
 * One grid. With all of them open, Documents and files each have a group, led by
 * one row of Documents and five rows of files, however many fit side by side.
 */
function PlanFileGrid({
  id,
  showAll,
  grouped,
  documents,
  files,
}: {
  id: string;
  showAll: boolean;
  grouped: boolean;
  documents: ReactElement[];
  files: ReactElement[];
}) {
  const grid = useRef<HTMLUListElement>(null);
  const [across, setAcross] = useState(5);
  useEffect(() => {
    const list = grid.current;
    if (!list || !grouped) return;
    const observer = new ResizeObserver(() => {
      const columns = getComputedStyle(list).gridTemplateColumns;
      if (columns) setAcross(columns.split(" ").length);
    });
    observer.observe(list);
    return () => observer.disconnect();
  }, [grouped]);
  return (
    <ul
      ref={grid}
      id={id}
      className="file-grid ticket-files-grid"
      aria-label="Plan files and Documents"
      data-show-all={showAll || undefined}
      style={{ "--ticket-file-width": `${cardWidth}px` } as CSSProperties}
    >
      {grouped ? (
        <>
          <PlanFileGroup name="Documents" rows={1} across={across}>
            {documents}
          </PlanFileGroup>
          <PlanFileGroup name="Files" rows={5} across={across}>
            {files}
          </PlanFileGroup>
        </>
      ) : (
        [...documents, ...files]
      )}
    </ul>
  );
}

/** A heading, the rows that fit and one button for the rest, as items of the grid. */
function PlanFileGroup({
  name,
  rows,
  across,
  children,
}: {
  name: string;
  rows: number;
  across: number;
  children: ReactElement[];
}) {
  const [open, setOpen] = useState(false);
  const shown = open ? children : children.slice(0, across * rows);
  const more = children.length - across * rows;
  return (
    <>
      <li className="plan-record-file-group">
        <h3>{name}</h3>
        <Count>{children.length}</Count>
      </li>
      {shown}
      {more > 0 && (
        <li className="plan-record-file-more">
          {/* Stays once pressed, so the keyboard keeps its place. */}
          <Button
            variant="ghost"
            size="quiet"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {open ? "Show fewer" : `Show ${more.toLocaleString("en-US")} more`}
          </Button>
        </li>
      )}
    </>
  );
}

/** A Plan Document as a card: its first page as paper, "Document · Spec" under it. */
function PlanDocumentCard({
  doc,
  isSpec,
  view,
  state,
  menu,
  onOpen,
}: {
  doc: PlanDocument;
  isSpec: boolean;
  view: View;
  state: Pick<PlanViewState, "apply" | "pending">;
  menu: ReactNode;
  onOpen: () => void;
}) {
  const [ref, near] = useNearViewport<HTMLDivElement>();
  // A Tab names the kind only: "Spec" or "Document".
  const inTab = useInRecordTab();
  const caption = (
    inTab
      ? [isSpec ? "Spec" : "Document", doc.trashed ? "In Trash" : null]
      : [
          "Document",
          isSpec ? "Spec" : "Linked",
          doc.trashed ? "In Trash" : null,
        ]
  )
    .filter(Boolean)
    .join(" · ");
  return (
    <PlanDocumentContextMenu doc={doc} view={view} state={state} ring="card">
      <li className="file-card-item">
        <FileCard
          ref={ref}
          glyph={<FileText aria-hidden="true" />}
          label="DOC"
          name={doc.heading}
          caption={caption}
          still={
            <DocumentPage
              id={doc.id}
              title={doc.heading}
              wanted={near}
              paper={false}
            />
          }
          onOpen={onOpen}
          action={menu}
          width={cardWidth}
        />
      </li>
    </PlanDocumentContextMenu>
  );
}
