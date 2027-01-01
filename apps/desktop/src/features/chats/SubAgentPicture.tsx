import { useCallback, useContext, useEffect, useState } from "react";
import { useChatClient, type StepPicture } from "./client";
import { ChatFilesContext } from "./files";
import { lastOf } from "./model";
import {
  usePictureSource,
  watchStepPictures,
} from "./step-picture-availability";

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
  if (!source || problem || !preview) return null;
  return (
    <div className="chat-subagent-picture">
      <button
        type="button"
        className="chat-step-picture"
        aria-label={`Open screenshot from ${title}`}
        onClick={(event) =>
          preview(
            { kind: "pictures", pictureId: picture.id, title: "Screenshots" },
            event.currentTarget,
          )
        }
      >
        <img src={source} alt="" draggable={false} onError={() => failed()} />
      </button>
    </div>
  );
}

export function SubAgentPicture({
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
