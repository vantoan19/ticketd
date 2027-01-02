import { useContext, useEffect, useRef, useState } from "react";
import { lazyView } from "@/app/lazy-view";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { ContextGraphNavigation } from "@/features/documents/navigation";
import { useOwnerEndingGuard } from "@/features/tabs/owner-ending";
import { LazyDocumentPicker } from "@/features/tickets/LazyPickers";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plansClient } from "@/lib/api/plans";
import {
  focusableRecordTarget,
  openRecordTarget,
} from "@/lib/context-menu-policy";
import { useSteady } from "@/lib/steady";
import { skip, useRead, useWrote } from "@/lib/workspace-reads";
import { PlanActionRows } from "./PlanActionRows";
import { planReviewRead } from "./review/reads";

const LazyPlanReviewDialog = lazyView(() =>
  import("./review/PlanReviewDialog").then((module) => module.PlanReviewDialog),
);

const LazyPlanRenameDialog = lazyView(() =>
  import("./PlanRenameDialog").then((module) => module.PlanRenameDialog),
);

export type PlanMenuAction =
  | { kind: "rename"; anchor: HTMLElement | null }
  | { kind: "link"; anchor: HTMLElement | null }
  | { kind: "startChat" }
  | { kind: "review"; anchor: HTMLElement | null }
  | { kind: "archive"; archived: boolean; anchor: HTMLElement | null };

export function PlanRowMenuBody({
  plan,
  onOpen,
  onAction,
}: {
  plan: { id: string; name: string; archived: boolean };
  onOpen: () => void;
  onAction: (action: PlanMenuAction) => void;
}) {
  const openGraph = useContext(ContextGraphNavigation);
  const review = useRead(planReviewRead, plan.archived ? skip : plan.id).value;
  return (
    <PlanActionRows
      actions={{
        onOpen,
        ...(openGraph && { onOpenGraph: () => openGraph(plan.id) }),
        ...(!plan.archived && { todayId: plan.id }),
        // Nothing to choose, nothing to offer.
        ...((review?.can_choose || review?.once) && {
          review: () =>
            onAction({ kind: "review", anchor: openRecordTarget() }),
        }),
        ...(!plan.archived && {
          rename: {
            run: () => onAction({ kind: "rename", anchor: openRecordTarget() }),
          },
          linkDocument: {
            run: () => onAction({ kind: "link", anchor: openRecordTarget() }),
          },
          startChat: {
            run: () => onAction({ kind: "startChat" }),
          },
        }),
        archive: {
          archived: plan.archived,
          run: () =>
            onAction({
              kind: "archive",
              archived: !plan.archived,
              anchor: !plan.archived ? openRecordTarget() : null,
            }),
        },
      }}
    />
  );
}

export function PlanRowMenuHost({
  plan,
  pendingAction,
  onClearAction,
}: {
  plan: { id: string; name: string; archived: boolean };
  pendingAction: PlanMenuAction | null;
  onClearAction: () => void;
}) {
  const statusLine = useStatusLine();
  const wrote = useWrote();
  const { requestChat } = useChatRequests();
  const ownerEnding = useOwnerEndingGuard();
  const anchor = useRef<HTMLElement | null>(null);
  const [renaming, setRenaming] = useState(false);
  const [renameMounted, setRenameMounted] = useState(false);
  const [name, setName] = useState(plan.name);
  const [renameFailure, setRenameFailure] = useState<FailureDescription | null>(
    null,
  );
  const [saving, setSaving] = useState(false);
  const [linking, setLinking] = useState(false);
  const [reviewing, setReviewing] = useState(false);
  const [reviewMounted, setReviewMounted] = useState(false);
  const blocked = name.trim() ? null : "A Plan needs a name.";

  const fail = (action: string, retry: () => void, reason: unknown) => {
    const failure = describeFailure(reason, action);
    statusLine.show({
      tone: "error",
      message: `${failure.title}. ${failure.sentence}`,
      details: failure.details,
      ...(failure.action === "retry" && {
        action: { label: "Retry", run: retry },
      }),
    });
  };
  const setArchived = (archived: boolean, target: HTMLElement | null) => {
    const change = () =>
      plansClient.change(plan.id, null, archived).then(
        async () => {
          await wrote();
          statusLine.show({
            message: `${archived ? "Archived" : "Reactivated"} ${plan.name}`,
            undo: () => {
              const undoChange = () =>
                plansClient
                  .change(plan.id, null, !archived)
                  .then(() => wrote());
              if (!archived) {
                return ownerEnding
                  .guard(
                    {
                      owner: { kind: "plan", id: plan.id },
                      name: plan.name,
                      action: "archive",
                    },
                    undoChange,
                  )
                  .then(() => undefined);
              }
              return undoChange();
            },
          });
        },
        (reason: unknown) =>
          fail(
            `${archived ? "archive" : "reactivate"} ${plan.name}`,
            () => void change(),
            reason,
          ),
      );
    if (archived) {
      anchor.current = target;
      void ownerEnding.guard(
        {
          owner: { kind: "plan", id: plan.id },
          name: plan.name,
          action: "archive",
          resolveReturnFocus: () => focusableRecordTarget(anchor.current),
        },
        change,
      );
      return;
    }
    void change();
  };
  const startChat = () => {
    const start = () =>
      plansClient.show(plan.id, 0, 0, true).then(
        (view) => {
          const spec = view.documents.find(
            (document) =>
              document.id === view.plan.spec_document_id && !document.trashed,
          );
          requestChat({
            kind: "new",
            start: {
              intent: "discuss",
              plan: { kind: "plan", id: plan.id, title: plan.name },
              spec: spec
                ? { kind: "document", id: spec.id, title: spec.heading }
                : null,
              folder: null,
            },
          });
        },
        (reason: unknown) => fail("start a chat", () => void start(), reason),
      );
    void start();
  };

  const runAction = useSteady((action: PlanMenuAction) => {
    switch (action.kind) {
      case "rename":
        anchor.current = action.anchor;
        setName(plan.name);
        setRenameFailure(null);
        setRenameMounted(true);
        setRenaming(true);
        break;
      case "link":
        anchor.current = action.anchor;
        setLinking(true);
        break;
      case "startChat":
        startChat();
        break;
      case "review":
        anchor.current = action.anchor;
        setReviewMounted(true);
        setReviewing(true);
        break;
      case "archive":
        setArchived(action.archived, action.anchor);
        break;
    }
  });

  useEffect(() => {
    if (!pendingAction) return;
    onClearAction();
    runAction(pendingAction);
  }, [pendingAction, onClearAction, runAction]);

  async function saveName() {
    if (saving || blocked) return;
    setSaving(true);
    setRenameFailure(null);
    try {
      await plansClient.change(plan.id, name, null);
      await wrote();
      setRenaming(false);
    } catch (reason) {
      setRenameFailure(describeFailure(reason, `rename ${plan.name}`));
    } finally {
      setSaving(false);
    }
  }

  return (
    <>
      {renameMounted && (
        <LazyPlanRenameDialog
          open={renaming}
          onOpenChange={setRenaming}
          onExitComplete={() => setRenameMounted(false)}
          resolveReturnFocus={() => focusableRecordTarget(anchor.current)}
          name={name}
          onNameChange={setName}
          saving={saving}
          blocked={blocked}
          failure={renameFailure}
          onSubmit={() => void saveName()}
        />
      )}
      {reviewMounted && (
        <LazyPlanReviewDialog
          planId={plan.id}
          open={reviewing}
          onOpenChange={setReviewing}
          onExitComplete={() => setReviewMounted(false)}
          resolveReturnFocus={() => focusableRecordTarget(anchor.current)}
        />
      )}
      <Popover open={linking} onOpenChange={setLinking}>
        <PopoverAnchor virtualRef={anchor} />
        <PopoverContent
          align="start"
          variant="list"
          className="w-80 max-w-(--radix-popover-content-available-width)"
          aria-label={`Link a Document to ${plan.name}`}
          onCloseAutoFocus={(event) => {
            if (preserveNewerFocus(event)) return;
            const target = focusableRecordTarget(anchor.current);
            if (target) {
              event.preventDefault();
              target.focus({ preventScroll: true });
            }
          }}
        >
          <LazyDocumentPicker
            includeSupport
            exclude={[]}
            onPick={(doc) => {
              setLinking(false);
              const link = () =>
                plansClient.setDocument(plan.id, doc.id, true).then(
                  async () => {
                    await wrote();
                    statusLine.show({
                      message: `Linked ${doc.heading} to ${plan.name}`,
                      undo: () =>
                        plansClient
                          .setDocument(plan.id, doc.id, false)
                          .then(() => wrote()),
                    });
                  },
                  (reason: unknown) =>
                    fail(
                      `link ${doc.heading} to ${plan.name}`,
                      () => void link(),
                      reason,
                    ),
                );
              void link();
            }}
          />
        </PopoverContent>
      </Popover>
      {ownerEnding.dialog}
    </>
  );
}
