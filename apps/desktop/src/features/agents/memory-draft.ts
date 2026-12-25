import { useState } from "react";
import type { AgentMemory, MemoryScope } from "@/features/agents/memory";

/** The select's value for a fact that applies across Projects. */
export const ALL = "all";

type Initial = Pick<AgentMemory, "text" | "scope">;

/** The fact and where it applies, as typed so far. */
export function useMemoryDraft(initial?: Initial) {
  const [text, setText] = useState(initial?.text ?? "");
  const [applies, setApplies] = useState(
    initial?.scope?.kind === "project" ? initial.scope.project_id : ALL,
  );
  const scope: MemoryScope =
    applies === ALL
      ? { kind: "all_projects" }
      : { kind: "project", project_id: applies };
  return { text, setText, applies, setApplies, scope };
}
