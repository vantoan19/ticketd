/** What the line and its queue are drawn from. */
import { lazy, useContext } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { AgentFace } from "@/features/agents/AgentFace";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { BesideChatContext } from "../comments/beside";
import { CommentsContext } from "../comments/context";
import { useSend } from "../comments/use-send";
import type { Work, WorkJob } from "./context";

/** The Chat's own card, loaded when something asks. */
export const RequestCard = lazy(() => import("./RequestCard"));

/** The Agent's face, or its harness's mark. */
export function Mark({ job }: { job: WorkJob }) {
  if (job.agent) return <AgentFace agent={job.agent} size={18} />;
  return (
    <HarnessMark
      harness={job.chat?.harness.id}
      markId={job.chat?.harness.mark_id}
      name={job.name}
      decorative
    />
  );
}

/** Opens the list of who answers, where there is a field to show it. */
export function useFieldChooser() {
  const comments = useContext(CommentsContext);
  const inChat = !!useContext(BesideChatContext);
  return comments?.writable && !inChat
    ? () => comments.send.setMenu(true)
    : null;
}

/** Who else could be asked. */
export function ChooseAnother({
  work,
  job,
  onChoose,
  moves,
}: {
  work: Work;
  job: WorkJob;
  onChoose: (to: string, continues: string | null) => void;
  /** Choosing moves what waits, so the field's own list is not enough. */
  moves?: boolean;
}) {
  const send = useSend(work.artifactId, work.versionId);
  const choose = useFieldChooser();
  const others = (send.found?.list ?? []).filter(
    (each) => !each.off && each.value !== `chat:${job.chat_id}`,
  );
  const continues = send.found?.continues?.chat_id ?? null;
  if (choose && !moves)
    return (
      <Button variant="edge" size="compact" onClick={choose}>
        Choose another
      </Button>
    );
  if (!job.comments.length || !others.length) return null;
  return (
    <DropdownMenu modal={false}>
      <DropdownMenuTrigger asChild>
        <Button variant="edge" size="compact">
          Choose another
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {others.map((each) => (
          <DropdownMenuItem
            key={each.value}
            onSelect={() => onChoose(each.value, continues)}
          >
            {each.name}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** Requests that wait behind what the Chat is doing. */
export function Next({
  jobs,
  takeBack,
}: {
  jobs: WorkJob[];
  takeBack: (job: WorkJob) => void;
}) {
  if (!jobs.length) return null;
  return (
    <ul className="design-queue" aria-label="Queued">
      {jobs.map((job) => (
        <li key={job.request_id}>
          <DesktopIcon name="ListPlus" size={14} />
          <p>
            <span>Next</span>{" "}
            {job.words.length > 1
              ? `${job.words.length} comments`
              : job.words[0]}
          </p>
          <IconButton
            label="Take back"
            size="icon-compact"
            onClick={() => takeBack(job)}
          >
            <DesktopIcon name="X" />
          </IconButton>
        </li>
      ))}
    </ul>
  );
}
