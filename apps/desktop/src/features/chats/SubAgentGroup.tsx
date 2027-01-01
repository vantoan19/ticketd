import {
  useCallback,
  useContext,
  useEffect,
  useState,
  type ReactNode,
} from "react";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { useChatClient, type StepPicture } from "./client";
import { ChatFilesContext } from "./files";
import { lastOf, type TurnRow } from "./model";
import {
  usePictureSource,
  watchStepPictures,
} from "./step-picture-availability";
import { SubAgentPicturesContext, SubAgentsContext } from "./sub-agent-context";

function Picture({
  chatId,
  picture,
  title,
  onUnavailable,
}: {
  chatId: string;
  picture: StepPicture;
  title: string;
  onUnavailable: (id: string) => void;
}) {
  const { preview } = useContext(ChatFilesContext);
  const { source, problem, failed } = usePictureSource(chatId, picture, false);
  useEffect(() => {
    if (problem) onUnavailable(picture.id);
  }, [problem, picture.id, onUnavailable]);
  if (!source || problem || !preview || !picture.width || !picture.height)
    return null;
  const aspect = Math.min(2.4, Math.max(0.46, picture.width / picture.height));
  return (
    <button
      type="button"
      className="chat-subagent-picture"
      style={{ flex: `${aspect} 1 0`, maxWidth: aspect * 200 }}
      aria-label={`Open screenshot from ${title}`}
      onClick={(event) =>
        preview(
          { kind: "pictures", pictureId: picture.id, title: "Screenshots" },
          event.currentTarget,
        )
      }
    >
      <span className="chat-step-picture" style={{ aspectRatio: aspect }}>
        <img src={source} alt="" draggable={false} onError={() => failed()} />
      </span>
      <span className="chat-fine">{title}</span>
    </button>
  );
}

function SubAgentPicture({
  chatId,
  pictures,
  title,
}: {
  chatId: string;
  pictures: readonly StepPicture[];
  title: string;
}) {
  const client = useChatClient();
  const [available, setAvailable] = useState<ReadonlySet<string> | null>(null);
  const [rejected, setRejected] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const reject = useCallback((id: string) => {
    setRejected((old) => new Set(old).add(id));
  }, []);
  useEffect(
    () => watchStepPictures(client, chatId, setAvailable),
    [client, chatId],
  );
  const picture = lastOf(
    pictures,
    ({ id }) => available?.has(id) === true && !rejected.has(id),
  );
  return picture ? (
    <Picture
      key={picture.id}
      chatId={chatId}
      picture={picture}
      title={title}
      onUnavailable={reject}
    />
  ) : null;
}

export function SubAgentGroup({
  rows,
  children,
}: {
  rows: readonly TurnRow[];
  children: ReactNode;
}) {
  const branchOf = useContext(SubAgentsContext);
  const byOwner = useContext(SubAgentPicturesContext);
  const { chatId, preview } = useContext(ChatFilesContext);
  const [ref, near] = useNearViewport<HTMLDivElement>("pane");
  const captures = new Map<
    string,
    { title: string; pictures: readonly StepPicture[] }
  >();
  if (near && chatId && preview) {
    for (const row of rows) {
      if (row.kind !== "sub_agent") continue;
      const agent = branchOf(row.item.sub_agent)?.agent;
      const pictures = byOwner.get(row.item.sub_agent);
      if (agent && agent.runs === row.item.run && pictures?.length)
        captures.set(agent.id, { title: agent.title, pictures });
    }
  }
  return (
    <div
      ref={ref}
      className="chat-subagent-group"
      role="group"
      aria-label="Sub-agents"
    >
      {children}
      {chatId && captures.size > 0 && (
        <div
          className="chat-subagent-pictures"
          role="group"
          aria-label="Sub-agent screenshots"
        >
          {Array.from(captures, ([id, { pictures, title }]) => (
            <SubAgentPicture
              key={`${chatId}:${id}`}
              chatId={chatId}
              pictures={pictures}
              title={title}
            />
          ))}
        </div>
      )}
    </div>
  );
}
