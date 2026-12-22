import { useState } from "react";
import type { Evidence, EvidenceInput } from "@/lib/api/client";
import type { FailureDescription } from "@/lib/api/describe-failure";

const blank: EvidenceInput = {
  kind: "pull_request",
  name: "",
  value: "",
  editing_agent: null,
};

/** Each owning record keeps its own draft for the lifetime of its view. */
export function useEvidenceDraft() {
  const [draft, setDraft] = useState<EvidenceInput>(blank);
  const [editing, setEditing] = useState<Evidence | null>(null);
  const [dialogError, setDialogError] = useState<FailureDescription | null>(
    null,
  );
  const [composing, setComposing] = useState(false);

  function discard() {
    setDraft(blank);
    setEditing(null);
    setDialogError(null);
  }

  function add() {
    if (editing) discard();
    setComposing(true);
  }

  function edit(item: Evidence) {
    setEditing(item);
    setDraft({
      kind: item.kind,
      name: item.name,
      value: item.value,
      editing_agent: item.editing_agent,
    });
    setDialogError(null);
    setComposing(true);
  }

  return {
    draft,
    setDraft,
    editing,
    dialogError,
    setDialogError,
    composing,
    setComposing,
    add,
    edit,
    discard,
  };
}
