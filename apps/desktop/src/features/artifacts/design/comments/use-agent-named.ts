import { useAgents } from "@/features/discussions/use-agents";

/**
 * The Personal Agent that is meant: by ID where one is recorded, else by the name or
 * handle a save or a Chat has for it. Wherever she is named, her own face stands.
 */
export function useAgentNamed(name: string | null, id?: string | null) {
  const agents = useAgents(!!(id || name));
  const wanted = name?.toLowerCase();
  return agents?.find((agent) =>
    id
      ? agent.id === id
      : agent.name.toLowerCase() === wanted || agent.handle === wanted,
  );
}
