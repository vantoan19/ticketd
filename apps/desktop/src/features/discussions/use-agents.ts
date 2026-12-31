/** The saved Agents a discussion can name. */
import { useEffect, useState } from "react";
import { agentsClient, type Agent } from "@/features/agents/client";

/** Undefined while loading, null when the list cannot be read. */
export function useAgents(read = true) {
  const [agents, setAgents] = useState<Agent[] | null>();
  useEffect(() => {
    if (!read) return;
    let stale = false;
    agentsClient.list().then(
      (list) => {
        if (!stale) setAgents(list);
      },
      // Commenting still works; only asking is unavailable.
      () => {
        if (!stale) setAgents(null);
      },
    );
    return () => {
      stale = true;
    };
  }, [read]);
  return agents;
}
