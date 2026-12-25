import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  useCallback,
  useContext,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { FailureState } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { DocumentEditor } from "@/features/documents/DocumentEditor";
import { documents, type Document } from "@/features/documents/api";
import {
  ContextGraphNavigation,
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import "./document-tab.css";

export type DocumentTabStageProps = {
  documentId: string;
  title?: string | undefined;
  active: boolean;
  preview: boolean;
  /**
   * Called synchronously the instant the user edits title, summary, body, or
   * metadata in a preview Document tab, keeping the tab before another preview
   * click can replace it.
   */
  onKeepPreview: () => void;
  onUnsavedChange?: ((unsaved: boolean) => void) | undefined;
  onTitleChange?: ((title: string) => void) | undefined;
  onOpenDocument?: ((id: string, title?: string) => void) | undefined;
  onOpenTicket?: ((reference: string) => void) | undefined;
  onOpenPlan?: ((id: string) => void) | undefined;
  onOpenGraph?: ((id: string) => void) | undefined;
  onClose?: (() => void) | undefined;
  readOnlyReason?: string | null | undefined;
  currentTicket?: string | null | undefined;
};

type LoadState =
  | { status: "idle"; documentId: string; attempt: number }
  | { status: "ready"; documentId: string; attempt: number; document: Document }
  | {
      status: "error";
      documentId: string;
      attempt: number;
      failure: FailureDescription;
    };

function resolvedDocumentTitle(document: Document): string {
  return (
    document.title?.trim() ||
    document.heading?.trim() ||
    document.origin_brief?.trim() ||
    "Document"
  );
}

/**
 * Narrow Document editor stage mounted inside a main object's Tabs panel.
 * Reuses `DocumentEditor` in compact mode (40px sticky `.document-reader-bar`,
 * live save status, `Edit`/`Done`, `⋯` actions, draft recovery, and conflict
 * safeguards) with NO `Open ↗` control — a Document never takes over as a main
 * object.
 */
export function DocumentTabStage({
  documentId,
  active,
  preview,
  onKeepPreview,
  onUnsavedChange,
  onTitleChange,
  onOpenDocument,
  onOpenTicket,
  onOpenPlan,
  onOpenGraph,
  onClose,
  readOnlyReason = null,
  currentTicket = null,
}: DocumentTabStageProps) {
  const openDocumentFromContext = useContext(DocumentNavigation);
  const openPlanFromContext = useContext(PlanNavigation);
  const openGraphFromContext = useContext(ContextGraphNavigation);
  const ticketNav = useContext(TicketNavigation);

  const [loadAttempt, setLoadAttempt] = useState(0);
  const [state, setState] = useState<LoadState>({
    status: "idle",
    documentId,
    attempt: 0,
  });

  const previewRef = useRef(preview);
  useLayoutEffect(() => {
    previewRef.current = preview;
  }, [preview]);

  const notifyLoadedTitle = useEffectEvent((nextTitle: string) => {
    onTitleChange?.(nextTitle);
  });

  useEffect(() => {
    let cancelled = false;
    void documents
      .show(documentId)
      .then((loaded) => {
        if (cancelled) return;
        setState({
          status: "ready",
          documentId,
          attempt: loadAttempt,
          document: loaded,
        });
        notifyLoadedTitle(resolvedDocumentTitle(loaded));
      })
      .catch((error: unknown) => {
        if (cancelled) return;
        setState({
          status: "error",
          documentId,
          attempt: loadAttempt,
          failure: describeFailure(error, "open the Document"),
        });
      });
    return () => {
      cancelled = true;
    };
  }, [documentId, loadAttempt]);

  const handleDirtyEdit = useCallback(() => {
    if (!previewRef.current) return;
    previewRef.current = false;
    onKeepPreview();
  }, [onKeepPreview]);

  const handleSaved = useCallback(
    (saved: Document) => {
      setState({
        status: "ready",
        documentId: saved.id,
        attempt: loadAttempt,
        document: saved,
      });
      onTitleChange?.(resolvedDocumentTitle(saved));
    },
    [loadAttempt, onTitleChange],
  );

  const handleClose = useCallback(() => {
    onClose?.();
  }, [onClose]);

  const handleOpenDocument = useCallback(
    (id: string) => {
      if (onOpenDocument) {
        onOpenDocument(id);
        return;
      }
      openDocumentFromContext?.(id);
    },
    [onOpenDocument, openDocumentFromContext],
  );

  const handleOpenTicket = onOpenTicket ?? ticketNav ?? undefined;
  const handleOpenPlan = onOpenPlan ?? openPlanFromContext ?? undefined;
  const handleOpenGraph = onOpenGraph ?? openGraphFromContext ?? undefined;

  const currentReady =
    state.status === "ready" &&
    state.documentId === documentId &&
    state.attempt === loadAttempt
      ? state.document
      : null;
  const currentError =
    state.status === "error" &&
    state.documentId === documentId &&
    state.attempt === loadAttempt
      ? state.failure
      : null;

  return (
    <div
      className="document-tab-stage"
      data-document-tab-stage={documentId}
      tabIndex={-1}
    >
      {currentReady ? (
        <DocumentEditor
          key={currentReady.id}
          initial={currentReady}
          compact
          active={active}
          readOnlyReason={readOnlyReason}
          currentTicket={currentTicket}
          onClose={handleClose}
          onSaved={handleSaved}
          onDirtyEdit={handleDirtyEdit}
          onUnsavedChange={onUnsavedChange}
          onOpenDocument={handleOpenDocument}
          {...(handleOpenTicket && { onOpenTicket: handleOpenTicket })}
          {...(handleOpenPlan && { onOpenPlan: handleOpenPlan })}
          {...(handleOpenGraph && { onOpenGraph: handleOpenGraph })}
        />
      ) : (
        <>
          <header
            className="ui-reader-bar document-reader-bar"
            data-document-reader-bar=""
          >
            <span className="document-reader-bar-identity">
              <DesktopIcon name="FileText" size={15} />
              <span className="ui-reader-bar-title document-reader-bar-title">
                Document
              </span>
            </span>
          </header>
          {currentError ? (
            <div className="document-tab-error">
              <FailureState
                failure={currentError}
                onRetry={() => setLoadAttempt((attempt) => attempt + 1)}
              />
            </div>
          ) : (
            <div
              className="document-tab-loading"
              role="status"
              aria-label="Loading Document"
            >
              <Skeleton className="h-6 w-2/3" />
              <Skeleton className="h-4 w-full" />
              <Skeleton className="h-4 w-5/6" />
              <Skeleton className="h-4 w-3/4" />
            </div>
          )}
        </>
      )}
    </div>
  );
}
