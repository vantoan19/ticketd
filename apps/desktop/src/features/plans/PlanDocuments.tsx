import {
  useContext,
  useId,
  useState,
  type ReactElement,
  type RefObject,
} from "react";
import {
  ArrowUpRight,
  FileText,
  Link2,
  MoreHorizontal,
  Star,
  StarOff,
  Unlink,
} from "@/lib/icons";
import {
  ContextMenuTarget,
  type ContextRing,
} from "@/components/ui/context-menu-target";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useCopyText } from "@/components/ui/use-copy-text";
import { documentLinkMarkdown } from "@/features/documents/document-link";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import { RecordLink } from "@/components/ui/record-link";
import { DocumentNavigation } from "@/features/documents/navigation";
import { LazyDocumentPicker } from "@/features/tickets/LazyPickers";
import "./plan-pickers.css";
import { plansClient, type View } from "@/lib/api/plans";
import { usePlanAction, type PlanViewState } from "./usePlanView";
import "./plan-overview-panels.css";

type PlanDocument = View["documents"][number];
type Actions = Pick<PlanViewState, "apply" | "pending">;

/** Setting and clearing the spec, and taking a Document out of the Plan, each with Undo. */
function usePlanDocumentActions(view: View, state: Actions) {
  const act = usePlanAction(state);
  const { id: planId, name: planName } = view.plan;
  const specId = view.plan.spec_document_id;
  const spec = view.documents.find((doc) => doc.id === specId);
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
  const remove = (doc: PlanDocument) =>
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
  return { setSpec, remove };
}

/**
 * A linked Document's actions on the Plan's Overview, written once for its ⋯
 * menu and its right-click menu. Spec and Remove stay out of an archived Plan.
 */
export function PlanDocumentRows({
  doc,
  view,
  state,
}: {
  doc: PlanDocument;
  view: View;
  state: Actions;
}) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const openDocument = useContext(DocumentNavigation);
  const copy = useCopyText();
  const { setSpec, remove } = usePlanDocumentActions(view, state);
  const isSpec = doc.id === view.plan.spec_document_id;
  return (
    <>
      {openDocument && (
        <>
          <Item
            onSelect={() => openDocument(doc.id, `Back to ${view.plan.name}`)}
          >
            <ArrowUpRight aria-hidden />
            Open
            <Shortcut>↵</Shortcut>
          </Item>
          <Separator />
        </>
      )}
      {!view.plan.archived &&
        (isSpec ? (
          <Item onSelect={() => setSpec(null)}>
            <StarOff aria-hidden="true" />
            Stop using as spec
          </Item>
        ) : (
          <Item disabled={doc.trashed} onSelect={() => setSpec(doc)}>
            <Star aria-hidden="true" />
            Set as spec
          </Item>
        ))}
      <Item
        onSelect={() =>
          copy("Markdown link", documentLinkMarkdown(doc.id, doc.heading))
        }
      >
        <Link2 aria-hidden />
        Copy Markdown link
      </Item>
      {!view.plan.archived && (
        <>
          <Separator />
          <Item variant="destructive" onSelect={() => remove(doc)}>
            <Unlink aria-hidden="true" />
            Remove from Plan
          </Item>
        </>
      )}
    </>
  );
}

/** A Document the Plan links (its spec or a supporting one), with its right-click menu. */
export function PlanDocumentContextMenu({
  doc,
  view,
  state,
  ring = "row",
  children,
}: {
  doc: PlanDocument;
  view: View;
  state: Actions;
  ring?: ContextRing;
  children: ReactElement;
}) {
  return (
    <ContextMenuTarget
      label={`${doc.heading} actions`}
      ring={ring}
      menu={() => <PlanDocumentRows doc={doc} view={view} state={state} />}
    >
      {children}
    </ContextMenuTarget>
  );
}

export function PlanDocuments({ view, state }: { view: View; state: Actions }) {
  const headingId = useId();
  const [expanded, setExpanded] = useState(false);
  const openDocument = useContext(DocumentNavigation);
  const { name: planName, archived } = view.plan;
  const specId = view.plan.spec_document_id;
  const spec = view.documents.find((doc) => doc.id === specId);
  const documents = spec
    ? [spec, ...view.documents.filter((doc) => doc.id !== spec.id)]
    : view.documents;
  if (!documents.length) return null;
  const shown = expanded ? documents : documents.slice(0, 6);
  return (
    <section aria-labelledby={headingId}>
      <h2 className="plan-overview-section-heading flex items-center gap-2">
        <span id={headingId}>Documents</span> <Count>{documents.length}</Count>
      </h2>
      <ul className="plan-overview-documents" role="list">
        {shown.map((doc) => (
          <PlanDocumentContextMenu
            key={doc.id}
            doc={doc}
            view={view}
            state={state}
          >
            <li>
              <RecordLink
                variant="row"
                aria-label={[
                  doc.heading,
                  doc.id === specId && "Spec",
                  doc.trashed && "In Trash",
                ]
                  .filter(Boolean)
                  .join(", ")}
                onClick={() => openDocument?.(doc.id, `Back to ${planName}`)}
              >
                <FileText
                  size={16}
                  aria-hidden="true"
                  className="text-muted-foreground"
                />
                <span className="plan-overview-document-title">
                  {doc.heading}
                </span>
                {doc.id === specId && <Badge variant="filled">Spec</Badge>}
                {doc.trashed && <Badge size="sm">In Trash</Badge>}
              </RecordLink>
              {!archived && (
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <IconButton
                      label={`Actions for ${doc.heading}`}
                      size="icon-row-action"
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
              )}
            </li>
          </PlanDocumentContextMenu>
        ))}
      </ul>
      {documents.length > 6 && (
        <Button
          variant="ghost"
          size="xs"
          aria-expanded={expanded}
          onClick={() => setExpanded(!expanded)}
        >
          {expanded ? "Show fewer" : `Show all ${documents.length}`}
        </Button>
      )}
    </section>
  );
}

export function PlanDocumentPicker({
  view,
  state,
  linking,
  onLinkingChange,
  anchor,
}: {
  view: View;
  state: Actions;
  linking: boolean;
  onLinkingChange: (open: boolean) => void;
  anchor: RefObject<HTMLElement | null>;
}) {
  const { id: planId, name: planName } = view.plan;
  const act = usePlanAction(state);
  return (
    <Popover open={linking} onOpenChange={onLinkingChange}>
      <PopoverAnchor virtualRef={anchor} />
      <PopoverContent
        align="end"
        variant="list"
        aria-label={`Link a Document to ${planName}`}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          anchor.current?.focus();
        }}
      >
        <div className="plan-link-document">
          {linking && (
            <LazyDocumentPicker
              includeSupport
              exclude={view.documents.map((doc) => doc.id)}
              onPick={(doc) => {
                onLinkingChange(false);
                void act(
                  () => plansClient.setDocument(planId, doc.id, true),
                  `link ${doc.heading} to ${planName}`,
                  {
                    message: `Linked ${doc.heading} to ${planName}`,
                    undo: () =>
                      state.apply(() =>
                        plansClient.setDocument(planId, doc.id, false),
                      ),
                  },
                );
              }}
            />
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
