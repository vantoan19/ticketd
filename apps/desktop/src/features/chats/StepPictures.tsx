import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { ImageStage } from "@/features/attachments/ImageStage";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { Image } from "@/lib/icons";
import { useChatClient, type StepPicture } from "./client";
import { ChatFilesContext } from "./files";

const names = {
  screenshot: "Screenshot",
  opened_image: "Opened image",
  tool_image: "Tool image",
};
const gap = 8;
const overflowWidth = 44;
const aspect = ({ width, height }: StepPicture) =>
  width && height ? Math.min(2.4, Math.max(0.46, width / height)) : 1;

function firstVisible(
  pictures: readonly StepPicture[],
  width: number,
  height: number,
) {
  let used = 0;
  let first = pictures.length;
  while (first > 0) {
    const next = aspect(pictures[first - 1]!) * height + (used ? gap : 0);
    const room = first > 1 ? width - overflowWidth - gap : width;
    if (used && used + next > room) break;
    used += next;
    first -= 1;
  }
  return first;
}

function usePictureSource(
  chatId: string,
  picture: StepPicture,
  original: boolean,
) {
  const client = useChatClient();
  const [source, setSource] = useState<string>();
  const [problem, setProblem] = useState<string>();
  useEffect(() => {
    if (!picture.width || !picture.height) return;
    let current = true;
    void client.readStepPicture(chatId, picture.id, original).then(
      (bytes) => {
        if (!current) return;
        if (!bytes.length) {
          setProblem("Preview expired");
          return;
        }
        // Data URLs keep previews in the document without a browser Blob backing file.
        let binary = "";
        for (let offset = 0; offset < bytes.length; offset += 8192)
          binary += String.fromCharCode(
            ...bytes.subarray(offset, offset + 8192),
          );
        setSource(`data:image/png;base64,${btoa(binary)}`);
      },
      () => {
        if (current) setProblem("Preview unavailable");
      },
    );
    return () => {
      current = false;
    };
  }, [client, chatId, picture.id, picture.width, picture.height, original]);
  return {
    source,
    problem: picture.width && picture.height ? problem : "Preview unavailable",
    failed: () => {
      setSource(undefined);
      setProblem("Preview unavailable");
    },
  };
}

function Thumbnail({
  chatId,
  picture,
}: {
  chatId: string;
  picture: StepPicture;
}) {
  const { source, problem, failed } = usePictureSource(chatId, picture, false);
  if (problem) return <span className="chat-fine">{problem}</span>;
  return source ? (
    <img src={source} alt="" draggable={false} onError={failed} />
  ) : null;
}

function Original({
  chatId,
  picture,
}: {
  chatId: string;
  picture: StepPicture;
}) {
  const { source, problem, failed } = usePictureSource(chatId, picture, true);
  const scroller = useRef<HTMLDivElement>(null);
  const keys = useRef<((event: KeyboardEvent) => void) | null>(null);
  const name = names[picture.kind];
  return (
    <div
      className="chat-picture-original"
      ref={scroller}
      tabIndex={0}
      role="region"
      aria-label={name}
      onKeyDown={(event) => keys.current?.(event)}
    >
      {source && picture.width && picture.height ? (
        <ImageStage
          file={{
            id: picture.id,
            display_name: name,
            original_filename: "preview.png",
          }}
          size={{ width: picture.width, height: picture.height }}
          url={source}
          onError={failed}
          scrollerRef={scroller}
          keysRef={keys}
        />
      ) : (
        <EmptyState
          icon={<Image />}
          title={problem ?? "Loading preview…"}
          role="status"
        />
      )}
    </div>
  );
}

export function StepPictures({
  pictures,
}: {
  pictures: readonly StepPicture[];
}) {
  const { chatId } = useContext(ChatFilesContext);
  const [ref, near] = useNearViewport<HTMLDivElement>("pane");
  const [width, setWidth] = useState(600);
  const [active, setActive] = useState<number | null>(null);
  const opener = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    const line = ref.current;
    if (!line) return;
    const measure = () => {
      if (line.clientWidth > 0) setWidth(line.clientWidth);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(line);
    return () => observer.disconnect();
  }, [ref]);
  if (!chatId || !pictures.length) return null;
  const height = width < 500 ? 140 : 200;
  const first = firstVisible(pictures, width, height);
  const selected = active === null ? undefined : pictures[active];
  const open = (index: number, from: HTMLButtonElement) => {
    opener.current = from;
    setActive(index);
  };
  return (
    <div
      className="chat-step-pictures"
      ref={ref}
      aria-label="Step pictures"
      role="group"
    >
      {first > 0 && (
        <button
          type="button"
          className="chat-step-picture-more"
          aria-label={`Open ${first} earlier picture${first === 1 ? "" : "s"}`}
          style={{ height }}
          onClick={(event) => open(first - 1, event.currentTarget)}
        >
          +{first}
        </button>
      )}
      {pictures.slice(first).map((picture, offset) => (
        <button
          key={picture.id}
          type="button"
          className="chat-step-picture"
          style={{ height, width: aspect(picture) * height }}
          aria-label={`Open ${names[picture.kind].toLowerCase()} ${first + offset + 1}`}
          onClick={(event) => open(first + offset, event.currentTarget)}
        >
          {near && (
            <Thumbnail
              key={`${chatId}:${picture.id}`}
              chatId={chatId}
              picture={picture}
            />
          )}
        </button>
      ))}
      <Dialog
        open={Boolean(selected)}
        onOpenChange={(isOpen) => {
          if (!isOpen) setActive(null);
        }}
      >
        {selected && active !== null && (
          <DialogContent
            size="viewer"
            variant="flush"
            returnFocus={opener}
            aria-describedby={undefined}
          >
            <div className="chat-picture-dialog">
              <header className="chat-picture-header">
                <DialogTitle>{`${names[selected.kind]} ${active + 1} of ${pictures.length}`}</DialogTitle>
                {pictures.length > 1 && (
                  <div className="chat-picture-navigation">
                    <Button
                      size="control"
                      variant="edge"
                      disabled={active === 0}
                      onClick={() => setActive(active - 1)}
                    >
                      Previous picture
                    </Button>
                    <Button
                      size="control"
                      variant="edge"
                      disabled={active === pictures.length - 1}
                      onClick={() => setActive(active + 1)}
                    >
                      Next picture
                    </Button>
                  </div>
                )}
              </header>
              <Original
                key={`${chatId}:${selected.id}`}
                chatId={chatId}
                picture={selected}
              />
            </div>
          </DialogContent>
        )}
      </Dialog>
    </div>
  );
}
