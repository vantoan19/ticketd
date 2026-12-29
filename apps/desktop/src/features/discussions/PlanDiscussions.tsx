/**
 * Comments on a Plan, with those on its spec Document beside them: a requirement keeps
 * one discussion, owned by the spec, wherever it is read from.
 */
import { use, useContext, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ChatFeatureContext } from "@/features/chats/use-chats";
import { useVisible } from "@/lib/workspace-reads";
import { agentRequests, type AskTarget } from "@/lib/api/agent-requests";
import { discussions, type Discussion } from "@/lib/api/discussions";
import type { View } from "@/lib/api/plans";
import { AskComposer } from "./AskComposer";
import { quotedWords } from "./row-words";
import { DiscussionPanel, type PanelView } from "./DiscussionPanel";
import { NewDiscussion } from "./NewDiscussion";
import type { Quote } from "./PanelShell";
import { unlessSent, useKept } from "./kept";
import { PlanSideContext } from "./plan-side";
import { returned, useReturnedDiscussion } from "./return-to";
import { askOn } from "./surface";
import { Thread } from "./Thread";
import { useDiscussionList } from "./use-discussion-list";
import "./discussions.css";
import "./hosts.css";

const listPlan = (id: string, includeResolved: boolean, offset?: number) =>
  discussions.list({ kind: "plan", id }, includeResolved, offset);
const listSpec = (id: string, includeResolved: boolean, offset?: number) =>
  discussions.list({ kind: "document", id }, includeResolved, offset);

export function PlanDiscussions({
  planId,
  name,
  spec,
  readOnly,
  onOpenSpec,
  onOpenTicket,
}: {
  planId: string;
  name: string;
  spec: View["documents"][number] | null;
  /** An archived Plan. */
  readOnly: boolean;
  onOpenSpec: () => void;
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  const [open, setOpen] = useState(false);
  const side = useContext(PlanSideContext);
  const host = side?.host ?? null;
  const claim = side?.claim;
  useEffect(() => {
    if (open && host && claim) return claim(() => setOpen(false));
  }, [open, host, claim]);
  const target: AskTarget = {
    discussionId: null,
    ...askOn({ kind: "plan", id: planId }),
    selection: null,
  };
  const [draft, setDraft] = useKept(`comment:${planId}`, "");
  const back = useReturnedDiscussion(planId);
  const visible = useVisible();
  // Also moves when an Agent's Chat does, so pickup is shown as it happens.
  // Skip subscribing while closed or hidden so live Chat streaming never redraws idle surfaces.
  const revision = open && visible ? use(ChatFeatureContext).revision : 0;
  const toggle = useRef<HTMLButtonElement>(null);
  const onPlan = useDiscussionList({
    sourceId: planId,
    load: listPlan,
    returning: back,
  });
  const onSpec = useDiscussionList({
    sourceId: spec?.id ?? null,
    load: listSpec,
  });
  const [view, setView] = useState<PanelView>(null);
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
    let made: string | null = null;
    const saved = await onPlan.write(
      JSON.stringify(["start", words]),
      "add the comment",
      async (requestId) => {
        const plan = { kind: "plan" as const, id: planId };
        made = (await discussions.start(plan, null, words, requestId))?.id;
      },
    );
    if (saved) {
      setDraft(unlessSent(words));
      setView(made);
    }
    return saved;
  };

  const ask = async (agentId: string, excluded: string[]) => {
    const words = draft.trim();
    if (!words) return false;
    let made: string | null = null;
    const sent = await onPlan.write(
      JSON.stringify(["ask", agentId, excluded, words]),
      "send to the Agent",
      async (requestId) => {
        const request = await agentRequests.send(target, {
          requestId,
          agentId,
          question: words,
          excluded,
        });
        made = request?.discussion_id ?? null;
      },
    );
    if (sent) {
      setDraft(unlessSent(words));
      setView(made);
    }
    return sent;
  };

  // Coming back from the Chat: the panel opens at the discussion it is about.
  const [focus, setFocus] = useState<string | null>(null);
  if (back && back !== focus) {
    setFocus(back);
    // The one asked for may be resolved.
    onPlan.setResolved(true);
    onSpec.setResolved(true);
    setView(back);
  }
  if (back && !open) setOpen(true);
  useEffect(() => {
    if (back && onPlan.items.some((item) => item.id === back)) returned();
  }, [back, onPlan.items]);

  const listOf = (item: Discussion) =>
    onSpec.items.some((other) => other.id === item.id) ? onSpec : onPlan;
  const quoteOf = (item: Discussion): Quote => {
    const { anchor, anchor_state: state } = item;
    if (!anchor) return { label: name, text: "Whole Plan" };
    const lost = state.state === "ambiguous" || state.state === "missing";
    return {
      label: lost ? "Original passage" : (spec?.heading ?? "Passage"),
      text: anchor.original_quote,
      lost,
      onShow: onOpenSpec,
    };
  };
  const failure = onPlan.failure ? onPlan : onSpec;

  const panel = open && (
    <DiscussionPanel
      className="plan-discussions-panel"
      takesFocus
      groups={[
        { label: "On the Plan", items: onPlan.items },
        ...(spec
          ? [
              {
                label: `On ${spec.heading}`,
                items: onSpec.items,
                action: (
                  <Button
                    type="button"
                    variant="link"
                    size="inline"
                    onClick={onOpenSpec}
                  >
                    Open spec
                  </Button>
                ),
              },
            ]
          : []),
      ]}
      words={quotedWords}
      view={view}
      onView={setView}
      failure={failure.failure}
      onRetry={failure.reload}
      resolved={resolved}
      onResolved={toggleResolved}
      more={
        more
          ? () => {
              onPlan.loadMore();
              onSpec.loadMore();
            }
          : undefined
      }
      onClose={() => {
        setOpen(false);
        toggle.current?.focus();
      }}
      fresh={
        readOnly
          ? null
          : (chrome) => (
              <NewDiscussion
                chrome={chrome}
                quote={{ label: name, text: "Whole Plan" }}
                composer={(contextSlot) => (
                  <AskComposer
                    keptKey={`plan:${planId}`}
                    target={target}
                    label="New comment"
                    comment="Comment"
                    value={draft}
                    onChange={setDraft}
                    onComment={start}
                    onAsk={ask}
                    contextSlot={contextSlot}
                    quotedFrom="About this Plan"
                  />
                )}
              />
            )
      }
      thread={(item, chrome) => {
        const list = listOf(item);
        const onSpecItem = list === onSpec;
        return (
          <Thread
            discussion={item}
            chrome={chrome}
            readOnly={readOnly || (onSpecItem && !!spec?.trashed)}
            // A passage can only be picked where it is on screen: in the spec.
            selection={null}
            canSelect={false}
            whole={onSpecItem ? "Document" : "Plan"}
            quote={quoteOf(item)}
            reloadKey={`${list.reloadKey}:${revision}`}
            write={list.write}
            onResolved={() => {
              onPlan.setResolved(true);
              onSpec.setResolved(true);
              setView(item.id);
            }}
            onSaved={list.reload}
            onOpenTicket={onOpenTicket}
          />
        );
      }}
    />
  );

  return (
    <div className="plan-discussions">
      <button
        ref={toggle}
        type="button"
        className="discussion-row"
        aria-expanded={open}
        aria-label={unresolved ? `Discussion (${count})` : "Discussion"}
        onClick={() => {
          setView(null);
          setOpen((value) => !value);
        }}
      >
        <DesktopIcon name="MessageSquare" />
        <span className="discussion-row-words">
          <strong>Discuss the Plan</strong>
          <small>
            {unresolved > 1 || more
              ? `${count} discussions`
              : `${name} · Whole Plan`}
          </small>
        </span>
        <DesktopIcon name="ChevronRight" size={14} />
      </button>
      {panel && host ? createPortal(panel, host) : panel}
    </div>
  );
}
