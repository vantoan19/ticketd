/** The mark of the Agent at work, beside the name of each screen it is on. */
import { useContext } from "react";
import { useChat } from "@/features/chats/use-chats";
import { useAgents } from "@/features/discussions/use-agents";
import { WorkContext } from "./context";
import { Mark } from "./parts";
import { busy, phaseOf } from "./phase";
import "./work.css";

export function WorkMarks({ screen }: { screen: string }) {
  const work = useContext(WorkContext);
  const here = work?.jobs.filter(
    (job) => busy(phaseOf(job)) && job.screens.includes(screen),
  );
  if (!here?.length) return null;
  return (
    <>
      {here.map((job) => (
        <span
          key={job.chat_id}
          className="design-agent"
          role="img"
          aria-label={`${job.name} is working on this screen`}
        >
          <Mark job={job} />
        </span>
      ))}
    </>
  );
}

/** The same mark where there is no Design yet: the Chat writes its first screens. */
export function WritingMark({
  chatId,
  agent,
}: {
  chatId: string;
  /** Who is writing, where the unfinished version says. */
  agent: string | null;
}) {
  const chat = useChat(chatId).snapshot?.chat;
  const own = useAgents()?.find((each) => each.name === agent);
  const name = own?.name ?? chat?.harness.name ?? agent ?? "An Agent";
  return (
    <span
      className="design-agent"
      role="img"
      aria-label={`${name} is working on this screen`}
    >
      <Mark job={{ agent: own, chat, name }} />
    </span>
  );
}
