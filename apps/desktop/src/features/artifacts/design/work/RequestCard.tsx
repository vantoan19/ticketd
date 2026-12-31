/** The approval or question of the Chat, as the Chat draws it. */
import { useSyncExternalStore, type ReactNode } from "react";
import { ActivityDock } from "@/features/chats/ActivityDock";
import { draftOf } from "@/features/chats/drafts";
import "@/features/chats/chats.css";
import type { Work, WorkJob } from "./context";

export default function RequestCard({
  work,
  job,
  stop,
}: {
  work: Work;
  job: WorkJob;
  stop: ReactNode;
}) {
  // The same drafts as the Chat's, so an answer under way shows in both places.
  const drafts = draftOf(work.client, job.chat_id).questions;
  const answerDrafts = useSyncExternalStore(drafts.subscribe, drafts.snapshot);
  if (!job.chat) return null;
  return (
    <div className="design-card">
      <ActivityDock
        chat={job.chat}
        requests={job.pending}
        asker={{ agents: job.chat.sub_agents }}
        showQueue={false}
        answerDrafts={answerDrafts}
        questionDrafts={drafts}
        onAnswer={(requestId, answer) =>
          work.client.answer(job.chat_id, requestId, answer)
        }
        onLeave={() => {}}
      />
      <div className="design-card-stop">{stop}</div>
    </div>
  );
}
