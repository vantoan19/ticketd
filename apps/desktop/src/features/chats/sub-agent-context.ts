import { createContext } from "react";
import type { AgentBranch } from "@/features/chats/sub-agents";

/** The Chat's sub-agents, for the rows that name them. */
export const SubAgentsContext = createContext<
  (id: string) => AgentBranch | undefined
>(() => undefined);

/** True inside a sub-agent's view: its failure marker says "This sub-agent failed". */
export const InSubAgent = createContext(false);
