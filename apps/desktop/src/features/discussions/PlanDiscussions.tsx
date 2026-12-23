/**
 * Comments on a Plan, with those on its spec Document beside them: a requirement keeps
 * one discussion, owned by the spec, wherever it is read from.
 */
import { useId, useEffect, useRef, useState } from "react";
import { MessageSquare } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useChatFeature } from "@/features/chats/use-chats";
import { agentRequests, type AskTarget } from "@/lib/api/agent-requests";
import { discussions } from "@/lib/api/discussions";
import type { View } from "@/lib/api/plans";
import { AskComposer } from "./AskComposer";
import { useKept } from "./kept";
import { returned, useReturnedDiscussion } from "./return-to";
import { askOn } from "./surface";
import { Thread } from "./Thread";
import { useDiscussionList } from "./use-discussion-list";
import "./discussions.css";

type List = ReturnType<typeof useDiscussionList>;

const listPlan = (id: string, includeResolved: boolean, offset?: number) =>
  discussions.list({ kind: "plan", id }, includeResolved, offset);
const listSpec = (id: string, includeResolved: boolean, offset?: number) =>
  discussions.list({ kind: "document", id }, includeResolved, offset);

export function PlanDiscussions({
  planId,
  spec,
  readOnly,
  onOpenSpec,
  onOpenTicket,
}: {
  planId: string;
  spec: View["documents"][number] | null;
  /** An archived Plan. */
  readOnly: boolean;
  onOpenSpec: () => void;
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  const [open, setOpen] = useState(false);
  const target: AskTarget = {
    discussionId: null,
    ...askOn({ kind: "plan", id: planId }),
    selection: null,
  };
  const [draft, setDraft] = useKept(`comment:${planId}`, "");
  const back = useReturnedDiscussion(planId);
  // Also moves when an Agent's Chat does, so pickup is shown as it happens.
  const { revision } = useChatFeature();
  const toggle = useRef<HTMLButtonElement>(null);
  const panelId = useId();
  const onPlan = useDiscussionList({
    sourceId: planId,
    load: listPlan,
    onScreen: open,
  });
  const onSpec = useDiscussionList({
    sourceId: spec?.id ?? null,
    load: listSpec,
    onScreen: open,
  });
  const resolved = onPlan.resolved;
  const toggleResolved = () => {
    onPlan.setResolved(!resolved);
    onSpec.setResolved(!resolved);
  };
  const unresolved = onPlan.unresolved + onSpec.unresolved;
  const more = onPlan.next !== null || onSpec.next !== null;
  const count = more ? `${unresolved}+` : String(unresolved);

  const start = async () => {
    const words = draft.trim();
    if (!words) return false;
    const saved = await onPlan.write(
      JSON.stringify(["start", words]),
      "add the comment",
      (requestId) =>
        discussions.start({ kind: "plan", id: planId }, null, words, requestId),
    );
    if (saved) setDraft("");
    return saved;
  };

  const ask = async (agentId: string, excluded: string[]) => {
    const words = draft.trim();
    if (!words) return false;
    const sent = await onPlan.write(
      JSON.stringify(["ask", agentId, excluded, words]),
      "send to the Agent",
      (requestId) =>
        agentRequests.send(target, {
          requestId,
          agentId,
          question: words,
          excluded,
        }),
    );
    if (sent) setDraft("");
    return sent;
  };

  // Coming back from the Chat: the panel opens at the discussion it is about.
  const [focus, setFocus] = useState<string | null>(null);
  if (back && back !== focus) {
    setFocus(back);
    // The one asked for may be resolved.
    onPlan.setResolved(true);
    onSpec.setResolved(true);
  }
  if (back && !open) setOpen(true);
  useEffect(() => {
    if (back && onPlan.items.some((item) => item.id === back)) returned();
  }, [back, onPlan.items]);

  return (
    <div className="plan-discussions">
      <Button
        ref={toggle}
        type="button"
        variant="ghost"
        size="compact"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={unresolved ? `Comments (${count})` : "Comments"}
        onClick={() => setOpen((value) => !value)}
      >
        <MessageSquare aria-hidden="true" />
        Comments{unresolved > 0 && ` ${count}`}
      </Button>
      {open && (
        <div
          id={panelId}
          className="plan-discussions-panel"
          onKeyDown={(event) => {
            if (event.key !== "Escape") return;
            event.preventDefault();
            event.stopPropagation();
            setOpen(false);
            toggle.current?.focus();
          }}
        >
          <Button
            type="button"
            variant="ghost"
            size="compact"
            aria-pressed={resolved}
            onClick={toggleResolved}
          >
            Show resolved
          </Button>
          {!readOnly && (
            <AskComposer
              keptKey={`plan:${planId}`}
              target={target}
              label="New comment"
              comment="Comment"
              value={draft}
              onChange={setDraft}
              onComment={start}
              onAsk={ask}
              placeholder="Comment on the Plan"
              quotedFrom="About this Plan"
            />
          )}
          <Threads
            label="On the Plan"
            list={onPlan}
            readOnly={readOnly}
            revision={revision}
            focus={focus}
            onShow={onOpenSpec}
            onOpenTicket={onOpenTicket}
          />
          {spec && (
            <section aria-label={`On ${spec.heading}`}>
              <header className="plan-discussions-spec">
                <h3>On {spec.heading}</h3>
                <Button
                  type="button"
                  variant="link"
                  size="inline"
                  onClick={onOpenSpec}
                >
                  Open spec
                </Button>
              </header>
              <Threads
                label={`Comments on ${spec.heading}`}
                list={onSpec}
                readOnly={readOnly || spec.trashed}
                revision={revision}
                focus={focus}
                onShow={onOpenSpec}
                onOpenTicket={onOpenTicket}
              />
            </section>
          )}
        </div>
      )}
    </div>
  );
}

function Threads({
  label,
  list,
  readOnly,
  revision,
  focus,
  onShow,
  onOpenTicket,
}: {
  label: string;
  list: List;
  readOnly: boolean;
  revision: unknown;
  focus: string | null;
  onShow: () => void;
  onOpenTicket: ((reference: string) => void) | undefined;
}) {
  return (
    <>
      {list.failure && (
        <FailureAlert
          size="compact"
          failure={list.failure}
          onRetry={list.reload}
        />
      )}
      <ul className="document-discussions-list" aria-label={label}>
        {list.items.map((item) => (
          <Thread
            key={item.id}
            discussion={item}
            readOnly={readOnly}
            // A passage can only be picked where it is on screen: in the spec.
            selection={null}
            canSelect={false}
            reloadKey={`${list.reloadKey}:${revision}`}
            write={list.write}
            onShow={onShow}
            focused={item.id === focus}
            onSaved={list.reload}
            onOpenTicket={onOpenTicket}
          />
        ))}
      </ul>
      {list.next !== null && (
        <Button
          type="button"
          variant="ghost"
          size="compact"
          onClick={list.loadMore}
        >
          Show more
        </Button>
      )}
    </>
  );
}
