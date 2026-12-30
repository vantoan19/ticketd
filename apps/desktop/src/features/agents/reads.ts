/** The reads every Agent surface shares: the sidebar, the pages and the pickers. */
import { agentsClient } from "@/features/agents/client";
import { proposalsClient } from "@/features/agents/proposals-client";
import { automationsClient } from "@/features/automations/client";
import { read } from "@/lib/workspace-reads";

export {
  agentChatsRead,
  agentsRead,
  agentWorkRead,
} from "@/features/agents/reads-boot";

/** Changes an Agent suggested to a profile, waiting for the person. */
export const proposalsRead = read({
  key: "agent-proposals",
  call: () => proposalsClient.list(),
  failure: "list the suggestions",
});

/** Automations, to name the ones that run an Agent and when. */
export const agentAutomationsRead = read({
  key: "agent-automations",
  call: () => automationsClient.automations(),
  failure: "list the Automations",
});

export const agentHomeRead = read({
  key: "agent-home",
  call: (id: string) => agentsClient.home(id),
  failure: "open the Agent’s Chat",
});
