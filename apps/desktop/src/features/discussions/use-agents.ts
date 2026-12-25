/** The saved Agents a discussion can name. */
import { useEffect, useState } from "react";
import { agentsClient, type Agent } from "@/features/agents/client";

/** Undefined while loading, null when the list cannot be read. */
export function useAgents() {
  const [agents, setAgents] = useState<Agent[] | null>();
  useEffect(() => {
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
  }, []);
  return agents;
}
