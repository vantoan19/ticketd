import {
  useCallback,
  useContext,
  useEffect,
  useState,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { ChevronRight, Image } from "@/lib/icons";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { useChatClient, type StepPicture } from "./client";
import { ChatFilesContext } from "./files";
import type { TurnRow } from "./model";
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

export function SubAgentGroup({
  rows,
  children,
  screenshots = "inline",
}: {
  rows: readonly TurnRow[];
  children?: ReactNode;
  screenshots?: "inline" | "hidden" | "result";
}) {
  const branchOf = useContext(SubAgentsContext);
  const byOwner = useContext(SubAgentPicturesContext);
  const { chatId, preview } = useContext(ChatFilesContext);
  const [ref, near] = useNearViewport<HTMLDivElement>("pane");
  const client = useChatClient();
  const [available, setAvailable] = useState<ReadonlySet<string> | null>(null);
  const [rejected, setRejected] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const reject = useCallback((id: string) => {
    setRejected((old) => (old.has(id) ? old : new Set([...old, id])));
  }, []);
  const captures = new Map<
    string,
    { title: string; pictures: readonly StepPicture[] }
  >();
  if (screenshots !== "hidden" && chatId && preview) {
    for (const row of rows) {
      if (row.kind !== "sub_agent") continue;
      const agent = branchOf(row.item.sub_agent)?.agent;
      const pictures = byOwner.get(row.item.sub_agent);
      if (agent && agent.runs === row.item.run && pictures?.length)
        captures.set(agent.id, { title: agent.title, pictures });
    }
  }
  const watch = near && captures.size > 0;
  useEffect(() => {
    if (watch && chatId) return watchStepPictures(client, chatId, setAvailable);
  }, [watch, client, chatId]);
  const visible = near
    ? Array.from(captures.values(), ({ title, pictures }) => ({
        title,
        pictures: pictures.filter(
          ({ id }) => available?.has(id) && !rejected.has(id),
        ),
      }))
    : [];
  const allPictures = visible.flatMap(({ pictures }) => pictures);
  const lastPicture = allPictures.at(-1);
  const result = screenshots === "result";
  if (result && captures.size === 0) return null;
  return (
    <div
      ref={ref}
      className={!result || lastPicture ? "chat-subagent-group" : undefined}
      role={result ? undefined : "group"}
      aria-label={result ? undefined : "Sub-agents"}
    >
      {children}
      {chatId && lastPicture && (
        <div
          className="chat-subagent-pictures"
          role="group"
          aria-label="Sub-agent screenshots"
        >
          {visible.map(({ pictures, title }) => {
            const picture = pictures.at(-1);
            return (
              picture && (
                <Picture
                  key={picture.id}
                  chatId={chatId}
                  picture={picture}
                  title={title}
                  onUnavailable={reject}
                />
              )
            );
          })}
        </div>
      )}
      {result && preview && lastPicture && allPictures.length > 1 && (
        <Button
          type="button"
          variant="ghost"
          size="control"
          className="w-full justify-start"
          onClick={(event) =>
            preview(
              {
                kind: "pictures",
                pictureId: lastPicture.id,
                title: "Screenshots",
              },
              event.currentTarget,
            )
          }
        >
          <Image aria-hidden />
          All {allPictures.length} screenshots
          <ChevronRight aria-hidden />
        </Button>
      )}
    </div>
  );
}
