/**
 * Comments on a Plan, with those on its spec Document beside them: a requirement keeps
 * one discussion, owned by the spec, wherever it is read from.
 */
import { useId, useRef, useState } from "react";
import { MessageSquare } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { discussions } from "@/lib/api/discussions";
import type { View } from "@/lib/api/plans";
import { Composer, Thread } from "./Thread";
import { useDiscussionList } from "./use-discussion-list";
import "./discussions.css";

type List = ReturnType<typeof useDiscussionList>;

export function PlanDiscussions({
  planId,
  spec,
  readOnly,
  onOpenSpec,
}: {
  planId: string;
  spec: View["documents"][number] | null;
  /** An archived Plan. */
  readOnly: boolean;
  onOpenSpec: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const toggle = useRef<HTMLButtonElement>(null);
  const panelId = useId();
  const onPlan = useDiscussionList({
    sourceId: planId,
    load: discussions.listPlan,
  });
  const onSpec = useDiscussionList({
    sourceId: spec?.id ?? null,
    load: discussions.list,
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
    if (!words) return;
    const saved = await onPlan.write(
      JSON.stringify(["start", words]),
      "add the comment",
      (requestId) => discussions.startOnPlan(planId, words, requestId),
    );
    if (saved) setDraft("");
  };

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
            <Composer
              label="New comment"
              submit="Comment"
              value={draft}
              onChange={setDraft}
              onSubmit={start}
              placeholder="Comment on the Plan"
            />
          )}
          <Threads
            label="On the Plan"
            list={onPlan}
            readOnly={readOnly}
            onShow={onOpenSpec}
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
                onShow={onOpenSpec}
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
  onShow,
}: {
  label: string;
  list: List;
  readOnly: boolean;
  onShow: () => void;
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
            reloadKey={list.reloadKey}
            write={list.write}
            onShow={onShow}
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
