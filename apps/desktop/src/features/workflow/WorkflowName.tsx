import { useLayoutEffect, useRef, useState } from "react";
import { Input } from "@/components/ui/input";
import type { Workflow } from "@/lib/api/workflow-contract";
import type { useWorkflowChange } from "./use-workflow-change";

export function WorkflowName({
  workflow,
  displayName = workflow.name,
  operation,
}: {
  workflow: Workflow;
  displayName?: string;
  operation: ReturnType<typeof useWorkflowChange>;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const editing = draft !== null;
  const keepFocus = useRef(false);
  const escaped = useRef(false);

  useLayoutEffect(() => {
    if (editing) {
      field.current?.focus();
      field.current?.select();
    } else if (keepFocus.current) {
      keepFocus.current = false;
      opener.current?.focus({ preventScroll: true });
    }
  }, [editing]);

  function save(returnFocus: boolean) {
    if (escaped.current || draft === null || operation.busy) return;
    keepFocus.current = returnFocus;
    const name = draft.trim();
    if (!name || name === workflow.name) {
      setDraft(null);
      return;
    }
    void operation.apply({
      request: { changes: [{ kind: "save_workflow", id: workflow.id, name }] },
      title: `Rename ${workflow.name}?`,
      label: "Rename workflow",
      message: `Renamed ${workflow.name} to ${name}`,
      onApplied: () =>
        setDraft((typed) => (typed?.trim() === name ? null : typed)),
    });
  }

  return editing ? (
    <Input
      ref={field}
      variant="inline"
      className="h-7"
      aria-label="Workflow name"
      value={draft}
      maxLength={80}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={() => save(false)}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Escape") {
          event.stopPropagation();
          escaped.current = true;
          keepFocus.current = true;
          setDraft(null);
        }
        if (event.key === "Enter") {
          event.preventDefault();
          save(true);
        }
      }}
    />
  ) : (
    <button
      type="button"
      className="wf-title-name"
      ref={opener}
      onClick={() => {
        escaped.current = false;
        setDraft(workflow.name);
      }}
    >
      {displayName}
    </button>
  );
}
