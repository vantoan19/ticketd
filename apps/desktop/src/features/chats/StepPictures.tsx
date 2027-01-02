import {
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { ImageStage } from "@/features/attachments/ImageStage";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { ChevronRight, Image } from "@/lib/icons";
import type { StepPicture } from "./client";
import { ChatFilesContext } from "./files";
import { usePictureSource } from "./step-picture-availability";

const names = {
  screenshot: "Screenshot",
  opened_image: "Opened image",
  generated_image: "Generated image",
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

function Thumbnail({
  chatId,
  picture,
  statusId,
}: {
  chatId: string;
  picture: StepPicture;
  statusId: string;
}) {
  const { source, problem, description, failed } = usePictureSource(
    chatId,
    picture,
    false,
  );
  if (problem)
    return (
      <span className="chat-fine" id={statusId}>
        {problem}
        {description && <span className="block">{description}</span>}
      </span>
    );
  return source ? (
    <img src={source} alt="" draggable={false} onError={() => failed()} />
  ) : null;
}

function Original({
  chatId,
  picture,
}: {
  chatId: string;
  picture: StepPicture;
}) {
  const { source, problem, description, failed } = usePictureSource(
    chatId,
    picture,
    true,
  );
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
          {...(description && { description })}
          role="status"
        />
      )}
    </div>
  );
}

export function StepPictures({
  pictures,
  turnResult = false,
}: {
  pictures: readonly StepPicture[];
  turnResult?: boolean;
}) {
  const { chatId, preview } = useContext(ChatFilesContext);
  const [ref, near] = useNearViewport<HTMLDivElement>("pane");
  const [width, setWidth] = useState(600);
  const [activeId, setActiveId] = useState<string>();
  const statusId = useId();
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
  const active = pictures.findIndex((picture) => picture.id === activeId);
  const selected = pictures[active];
  if (activeId && !selected) setActiveId(undefined);
  if (!chatId || !pictures.length) return null;
  const height = width < 500 ? 140 : 200;
  const first = firstVisible(pictures, width, height);
  const open = (index: number, from: HTMLButtonElement) => {
    const picture = pictures[index];
    if (picture?.kind === "screenshot" && preview) {
      preview(
        { kind: "pictures", pictureId: picture.id, title: "Screenshots" },
        from,
      );
      return;
    }
    opener.current = from;
    setActiveId(pictures[index]?.id);
  };
  const strip = (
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
          aria-label={`Open ${names[picture.kind].replace(/^[A-Z]/, (letter) => letter.toLowerCase())} ${first + offset + 1}`}
          aria-describedby={statusId + picture.id}
          onClick={(event) => open(first + offset, event.currentTarget)}
        >
          {near && (
            <Thumbnail
              key={`${chatId}:${picture.id}`}
              chatId={chatId}
              picture={picture}
              statusId={statusId + picture.id}
            />
          )}
        </button>
      ))}
    </div>
  );
  return (
    <>
      {turnResult ? (
        <Card variant="summary" asChild>
          <section aria-label="Generated images">
            <div className="chat-generated-image-strip bg-muted p-4">
              {strip}
            </div>
            <div className="p-1">
              <Button
                type="button"
                variant="ghost"
                size="control"
                className="w-full justify-start"
                onClick={(event) => open(0, event.currentTarget)}
              >
                <Image aria-hidden />
                {pictures.length} {pictures.length === 1 ? "image" : "images"}
                <ChevronRight aria-hidden />
              </Button>
            </div>
          </section>
        </Card>
      ) : (
        strip
      )}
      <Dialog
        open={Boolean(selected)}
        onOpenChange={(isOpen) => {
          if (!isOpen) setActiveId(undefined);
        }}
      >
        {selected && (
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
                      onClick={() => setActiveId(pictures[active - 1]?.id)}
                    >
                      Previous picture
                    </Button>
                    <Button
                      size="control"
                      variant="edge"
                      disabled={active === pictures.length - 1}
                      onClick={() => setActiveId(pictures[active + 1]?.id)}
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
    </>
  );
}
