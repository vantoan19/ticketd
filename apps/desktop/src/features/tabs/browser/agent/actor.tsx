import { useContext, type ReactNode } from "react";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsRead } from "@/features/agents/reads-boot";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useRead } from "@/lib/workspace-reads";
import { ReadsContext } from "@/lib/workspace-reads/reads-context";

export type Actor = { name: string; mark: ReactNode };
type Who = { agent: string | null; harness: { id: string; name: string } };

function HarnessActor({
  harness,
  children,
}: {
  harness: Who["harness"];
  children: (actor: Actor) => ReactNode;
}) {
  return children({
    name: harness.name,
    mark: <HarnessMark harness={harness.id} name={harness.name} decorative />,
  });
}

function PersonalActor({
  id,
  children,
}: {
  id: string;
  children: (actor: Actor) => ReactNode;
}) {
  const agent = useRead(agentsRead, null).value?.find((one) => one.id === id);
  return children({
    name: agent?.name ?? "The Agent",
    mark: <AgentFace agent={agent ?? { id, avatar: "" }} size={24} />,
  });
}

/**
 * Who drives a browser: the Chat's own agent, or a Personal Agent that was
 * addressed there (`<id>` or `<id>/project:<id>`).
 */
export function BrowserActor({
  agent,
  harness,
  children,
}: Who & { children: (actor: Actor) => ReactNode }) {
  const reads = useContext(ReadsContext) !== null;
  return agent && reads ? (
    <PersonalActor id={agent.split("/")[0]!}>{children}</PersonalActor>
  ) : (
    <HarnessActor harness={harness}>{children}</HarnessActor>
  );
}
