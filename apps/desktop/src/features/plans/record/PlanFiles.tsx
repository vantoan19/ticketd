import {
  useContext,
  useId,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import {
  FileText,
  MoreHorizontal,
  Paperclip,
  Play,
  Plus,
  Star,
  StarOff,
  Unlink,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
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
import { DocumentPage } from "@/features/tickets/DocumentPage";
import { useAttachmentItems } from "@/features/tickets/use-attachment-items";
import type { Attachment } from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plansClient, type View } from "@/lib/api/plans";
import { PlanDocumentPicker } from "../PlanDocuments";
import { PlanRing } from "../PlanProgress";
import { Badge } from "@/components/ui/badge";
import { usePlanAction, type PlanViewState } from "../usePlanView";
import "@/features/tickets/ticket-files.css";

const cardWidth = 140;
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
  const act = usePlanAction(state);
  const openDocument = useContext(DocumentNavigation);
  const headingId = useId();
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
  const fileItems = useAttachmentItems(
    files,
    (file) => {
      setError(null);
      setSelected(file);
    },
    cardWidth,
  );
  const limit = 4;
  const setSpec = (doc: PlanDocument | null) =>
    void act(
      () => plansClient.setSpec(planId, doc?.id ?? null),
      doc ? `use ${doc.heading} as the spec` : "stop using the spec",
      {
        message: doc
          ? `Set ${doc.heading} as the spec`
          : `Stopped using ${spec?.heading ?? "the Document"} as the spec`,
        undo: () => state.apply(() => plansClient.setSpec(planId, specId)),
      },
    );
  const unlink = (doc: PlanDocument) =>
    void act(
      () => plansClient.setDocument(planId, doc.id, false),
      `remove ${doc.heading} from ${planName}`,
      {
        message: `Removed ${doc.heading} from ${planName}`,
        undo: () =>
          state.apply(async () => {
            await plansClient.setDocument(planId, doc.id, true);
            if (doc.id === specId) await plansClient.setSpec(planId, doc.id);
          }),
      },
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
  const cards = [
    ...documents.map((doc) => (
      <PlanDocumentCard
        key={doc.id}
        doc={doc}
        isSpec={doc.id === specId}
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
                {doc.id === specId ? (
                  <DropdownMenuItem onSelect={() => setSpec(null)}>
                    <StarOff aria-hidden="true" />
                    Stop using as spec
                  </DropdownMenuItem>
                ) : (
                  <DropdownMenuItem
                    disabled={doc.trashed}
                    onSelect={() => setSpec(doc)}
                  >
                    <Star aria-hidden="true" className="text-icon-caution" />
                    Set as spec
                  </DropdownMenuItem>
                )}
                <DropdownMenuSeparator />
                <DropdownMenuItem
                  variant="destructive"
                  onSelect={() => unlink(doc)}
                >
                  <Unlink aria-hidden="true" />
                  Remove from Plan
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          )
        }
        onOpen={() => openDocument?.(doc.id, `Back to ${planName}`)}
      />
    )),
    ...fileItems,
  ];
  const hasMore = total > limit;
  const showAll = all && hasMore;
  return (
    <>
      {!folded && (
        <section
          className="plan-record-section ticket-files"
          aria-labelledby={headingId}
        >
          <SectionHeader
            title="Files & Documents"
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
                    <Play data-icon="inline-start" aria-hidden="true" />
                    Review {files.length}
                  </Button>
                )}
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button ref={anchor} variant="ghost" size="quiet">
                      <Plus data-icon="inline-start" aria-hidden="true" />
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
            <ul
              id={gridId}
              className="file-grid ticket-files-grid"
              aria-label="Plan files and Documents"
              data-show-all={showAll || undefined}
              style={
                { "--ticket-file-width": `${cardWidth}px` } as CSSProperties
              }
            >
              {showAll ? cards : cards.slice(0, limit)}
            </ul>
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

/** A Plan Document as a card: its first page as paper, "Document · Spec" under it. */
function PlanDocumentCard({
  doc,
  isSpec,
  menu,
  onOpen,
}: {
  doc: PlanDocument;
  isSpec: boolean;
  menu: ReactNode;
  onOpen: () => void;
}) {
  const [ref, near] = useNearViewport<HTMLDivElement>();
  const caption = [
    "Document",
    isSpec ? "Spec" : "Linked",
    doc.trashed ? "In Trash" : null,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <li className="file-card-item">
      <FileCard
        ref={ref}
        glyph={<FileText aria-hidden="true" />}
        label="DOC"
        name={doc.heading}
        caption={caption}
        still={<DocumentPage id={doc.id} title={doc.heading} wanted={near} />}
        onOpen={onOpen}
        action={menu}
        width={cardWidth}
      />
    </li>
  );
}
