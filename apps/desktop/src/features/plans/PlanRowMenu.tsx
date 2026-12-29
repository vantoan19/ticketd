import { useContext, useId, useRef, useState, type ReactElement } from "react";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import type { ContextRing } from "@/components/ui/context-menu-target";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatRequests } from "@/features/chats/use-chats";
import { ContextGraphNavigation } from "@/features/documents/navigation";
import { useOwnerEndingGuard } from "@/features/tabs/owner-ending";
import { LazyDocumentPicker } from "@/features/tickets/LazyPickers";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { PLAN_NAME_MAX_LENGTH } from "@/lib/limits";
import { plansClient } from "@/lib/api/plans";
import { useWrote } from "@/lib/workspace-reads";
import { PlanActionRows } from "./PlanActionRows";
import {
  focusableRecordTarget,
  openRecordTarget,
} from "@/lib/context-menu-policy";

/**
 * A Plan card or sidebar item that opens the Plan's shared actions on
 * right-click or Shift+F10, without opening the Plan. Rename opens a small
 * dialog; Archive and Reactivate act at once with Undo.
 */
export function PlanRowMenu({
  plan,
  onOpen,
  selected = false,
  ring = "row",
  children,
}: {
  plan: { id: string; name: string; archived: boolean };
  onOpen: () => void;
  selected?: boolean;
  ring?: ContextRing;
  children: ReactElement;
}) {
  const statusLine = useStatusLine();
  const wrote = useWrote();
  const openGraph = useContext(ContextGraphNavigation);
  const { requestChat } = useChatRequests();
  const ownerEnding = useOwnerEndingGuard();
  // The record the menu opened on; dialogs and pickers return focus to it.
  const anchor = useRef<HTMLElement | null>(null);
  const [renaming, setRenaming] = useState(false);
  const [renameMounted, setRenameMounted] = useState(false);
  const [name, setName] = useState(plan.name);
  const [renameFailure, setRenameFailure] = useState<FailureDescription | null>(
    null,
  );
  const [saving, setSaving] = useState(false);
  const [linking, setLinking] = useState(false);
  const nameId = useId();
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
  const setArchived = (archived: boolean) => {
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
      anchor.current = openRecordTarget();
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
      <ContextMenuTarget
        label={`${plan.name} actions`}
        ring={ring}
        selected={selected}
        menu={() => (
          <PlanActionRows
            actions={{
              onOpen,
              ...(openGraph && { onOpenGraph: () => openGraph(plan.id) }),
              ...(!plan.archived && {
                rename: {
                  run: () => {
                    anchor.current = openRecordTarget();
                    setName(plan.name);
                    setRenameFailure(null);
                    setRenameMounted(true);
                    setRenaming(true);
                  },
                },
                linkDocument: {
                  run: () => {
                    // The record whose menu is open (Radix marks its trigger
                    // open); the ring is absent when the Plan is the selection.
                    anchor.current = openRecordTarget();
                    setLinking(true);
                  },
                },
                startChat: { run: startChat },
              }),
              archive: {
                archived: plan.archived,
                run: () => setArchived(!plan.archived),
              },
            }}
          />
        )}
      >
        {children}
      </ContextMenuTarget>
      {renameMounted && (
        <DialogShell
          open={renaming}
          onOpenChange={setRenaming}
          onExitComplete={() => setRenameMounted(false)}
          resolveReturnFocus={() => focusableRecordTarget(anchor.current)}
          title="Rename Plan"
          size="sm"
          primaryLabel="Save name"
          blockedReason={saving ? "Saving…" : blocked}
          busy={saving}
          onSubmit={() => void saveName()}
          error={renameFailure && <FailureAlert failure={renameFailure} />}
        >
          <FieldGroup>
            <Field>
              <FieldLabel htmlFor={nameId}>Plan name</FieldLabel>
              <Input
                id={nameId}
                value={name}
                maxLength={PLAN_NAME_MAX_LENGTH}
                readOnly={saving}
                onFocus={(event) => event.currentTarget.select()}
                onChange={(event) => setName(event.target.value)}
              />
            </Field>
          </FieldGroup>
        </DialogShell>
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
          {linking && (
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
          )}
        </PopoverContent>
      </Popover>
      {ownerEnding.dialog}
    </>
  );
}
