import { useState } from "react";

/**
 * The transient state of a Plan's header: an unfinished rename and the dialogs
 * it opens. The header is drawn in one place or another as the workspace
 * changes shape, and a header that moves is a new one, so the workspace owns
 * this state and the header only shows it. It starts again for each Plan.
 */
export function usePlanHeaderState(planId: string | undefined) {
  const [renaming, setRenaming] = useState(false);
  const [name, setName] = useState("");
  const [nameError, setNameError] = useState("");
  const [linking, setLinking] = useState(false);
  const [optionsOpen, setOptionsOpen] = useState(false);
  const [owner, setOwner] = useState(planId);
  if (owner !== planId) {
    setOwner(planId);
    setRenaming(false);
    setName("");
    setNameError("");
    setLinking(false);
    setOptionsOpen(false);
  }
  return {
    renaming,
    setRenaming,
    name,
    setName,
    nameError,
    setNameError,
    linking,
    setLinking,
    optionsOpen,
    setOptionsOpen,
  };
}

export type PlanHeaderState = ReturnType<typeof usePlanHeaderState>;
