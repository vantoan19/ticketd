import {
  useContext,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { IconButton } from "@/components/ui/icon-button";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useOpenArtifact } from "@/features/artifacts/chat/artifact-open";
import { SaveChatFileContext } from "@/features/artifacts/save-as-artifact";
import { ImageStage } from "@/features/attachments/ImageStage";
import { attachments } from "@/lib/api/attachments";
import { ChevronLeft, ChevronRight, Image, MoreHorizontal } from "@/lib/icons";
import {
  useChatClient,
  type LinkedRecord,
  type StepPicture,
  type TranscriptItem,
} from "./client";
import { usePictureSource } from "./step-picture-availability";

type Entry = {
  picture: StepPicture;
  step: string;
  owner: string | null;
  name: string;
  at: string;
};

const pageSize = 8;
const clock = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });

function screenshots(items: readonly TranscriptItem[]) {
  const entries = new Map<string, Entry>();
  for (const item of items) {
    if (item.kind !== "steps") continue;
    for (const [index, step] of item.steps.entries()) {
      for (const picture of step.pictures ?? []) {
        if (picture.kind !== "screenshot" || entries.has(picture.id)) continue;
        entries.set(picture.id, {
          picture,
          step: `${item.id}:${index}`,
          owner: item.owner ?? null,
          name: step.target || "Screenshot",
          at: item.at,
        });
      }
    }
  }
  return Array.from(entries.values());
}

function GalleryThumbnail({
  chatId,
  picture,
}: {
  chatId: string;
  picture: StepPicture;
}) {
  const { source, problem, failed } = usePictureSource(chatId, picture, false);
  return source ? (
    <img src={source} alt="" draggable={false} onError={() => failed()} />
  ) : problem ? (
    <span>{problem}</span>
  ) : (
    <Image aria-hidden="true" />
  );
}

export function ChatPictureGallery({
  chatId,
  items,
  requested,
  request = 0,
  active = true,
  links,
  onLoadEarlier,
  loadingEarlier,
  onShowInChat,
}: {
  chatId: string;
  items: readonly TranscriptItem[];
  requested: string;
  request?: number | undefined;
  active?: boolean;
  links: readonly LinkedRecord[];
  onLoadEarlier?: (() => void) | undefined;
  loadingEarlier?: boolean | undefined;
  onShowInChat?: ((step: string, owner: string | null) => void) | undefined;
}) {
  const entries = useMemo(() => screenshots(items), [items]);
  const newest = entries.at(-1)?.picture.id;
  const initialChoice = requested === newest ? undefined : requested;
  const [lastRequest, setLastRequest] = useState(request);
  const [chosen, setChosen] = useState(initialChoice);
  const region = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    if (active) region.current?.focus({ preventScroll: true });
  }, [active, request]);
  if (request !== lastRequest) {
    setLastRequest(request);
    setChosen(initialChoice);
  }
  const index = entries.findIndex(
    ({ picture }) => picture.id === (chosen ?? newest),
  );
  const entry = entries[index];
  const strip = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!active) return;
    strip.current
      ?.querySelector('[aria-pressed="true"]')
      ?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [active, index]);
  const start = Math.floor(index / pageSize) * pageSize;
  const move = (offset: number) => {
    const next = entries[index + offset];
    if (next) setChosen(next.picture.id);
  };
  const onKey = (event: KeyboardEvent<HTMLElement>) => {
    if (
      event.defaultPrevented ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey
    )
      return;
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    if (
      event.target instanceof HTMLElement &&
      event.target.closest(".chat-picture-original")
    ) {
      region.current?.focus({ preventScroll: true });
    }
    move(event.key === "ArrowLeft" ? -1 : 1);
  };
  if (!active) return null;
  if (!entry)
    return <EmptyState icon={<Image />} title="Screenshot unavailable" />;
  return (
    <section
      ref={region}
      tabIndex={0}
      className="chat-picture-gallery"
      aria-label="Screenshots"
      onKeyDown={onKey}
    >
      <GalleryOriginal
        key={entry.picture.id}
        chatId={chatId}
        entry={entry}
        links={links}
        onShowInChat={() => onShowInChat?.(entry.step, entry.owner)}
      />
      <footer className="chat-gallery-film">
        {onLoadEarlier && (
          <Button
            variant="edge"
            size="control"
            busy={loadingEarlier ?? false}
            onClick={onLoadEarlier}
          >
            Load earlier
          </Button>
        )}
        <IconButton
          label="Previous"
          size="icon-control"
          disabled={index === 0}
          onClick={() => move(-1)}
        >
          <ChevronLeft />
        </IconButton>
        <div
          ref={strip}
          className="chat-gallery-strip q-scroll"
          role="group"
          aria-label="Screenshot thumbnails"
        >
          {entries
            .slice(start, start + pageSize)
            .map(({ picture, name }, offset) => (
              <button
                className="chat-step-picture"
                type="button"
                key={picture.id}
                aria-label={`Screenshot ${start + offset + 1}: ${name}`}
                aria-pressed={index === start + offset}
                onClick={() => setChosen(picture.id)}
              >
                <GalleryThumbnail chatId={chatId} picture={picture} />
              </button>
            ))}
        </div>
        <span className="chat-fine" aria-live="polite">
          {index + 1} of {entries.length}
        </span>
        <IconButton
          label="Next"
          size="icon-control"
          disabled={index === entries.length - 1}
          onClick={() => move(1)}
        >
          <ChevronRight />
        </IconButton>
        <Button
          variant="edge"
          size="control"
          aria-pressed={chosen === undefined}
          onClick={() => setChosen(undefined)}
        >
          Follow latest
        </Button>
      </footer>
    </section>
  );
}

function GalleryOriginal({
  chatId,
  entry,
  links,
  onShowInChat,
}: {
  chatId: string;
  entry: Entry;
  links: readonly LinkedRecord[];
  onShowInChat: () => void;
}) {
  const { picture, name, at } = entry;
  const { source, problem, failed } = usePictureSource(chatId, picture, true);
  const client = useChatClient();
  const status = useStatusLine();
  const save = useContext(SaveChatFileContext);
  const openArtifact = useOpenArtifact();
  const [attaching, setAttaching] = useState(false);
  const tickets = links.filter((link) => link.kind === "ticket");
  const readOriginal = async () => {
    const bytes = await client.readStepPicture(chatId, picture.id, true);
    if (!bytes.length) {
      failed("Preview expired");
      throw new Error("Preview expired");
    }
    return bytes.slice();
  };
  async function copy() {
    try {
      // WebKit requires starting the clipboard write during the gesture.
      const png = readOriginal().then(
        (data) => new Blob([data], { type: "image/png" }),
      );
      void png.catch(() => {});
      await navigator.clipboard.write([
        new ClipboardItem({ "image/png": png }),
      ]);
      status.show({ message: "Copied screenshot" });
    } catch {
      status.show({ message: "Couldn’t copy screenshot", tone: "error" });
    }
  }
  async function attach(reference: string) {
    setAttaching(true);
    try {
      const file = new File([await readOriginal()], "screenshot.png", {
        type: "image/png",
      });
      const kept = await attachments.upload(
        file,
        crypto.randomUUID(),
        () => {},
      );
      const request = crypto.randomUUID();
      const link = async () => {
        try {
          await attachments.setTicket(reference, kept.id, true, request);
          status.show({ message: `Attached screenshot to ${reference}` });
        } catch {
          status.show({
            message: `Screenshot saved to Files. Couldn’t attach to ${reference}.`,
            tone: "error",
            action: { label: "Retry", run: link },
          });
        }
      };
      await link();
    } catch {
      status.show({
        message: `Couldn’t attach screenshot to ${reference}`,
        tone: "error",
      });
    } finally {
      setAttaching(false);
    }
  }
  const scroller = useRef<HTMLDivElement>(null);
  const keys = useRef<((event: KeyboardEvent) => void) | null>(null);
  const timestamp = new Date(at);
  return (
    <>
      <div className="chat-gallery-tools">
        <strong className="chat-gallery-name">{name}</strong>
        {picture.width && picture.height && (
          <span className="chat-fine">
            {picture.width} × {picture.height} px
          </span>
        )}
        {Number.isFinite(timestamp.getTime()) && (
          <time className="chat-fine" dateTime={at}>
            {clock.format(timestamp)}
          </time>
        )}
        <Button variant="edge" size="control" onClick={onShowInChat}>
          Show in Chat
        </Button>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <IconButton
              label="More actions"
              size="icon-control"
              disabled={!source || Boolean(problem) || attaching}
            >
              <MoreHorizontal />
            </IconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem onSelect={() => void copy()}>
              Copy screenshot
            </DropdownMenuItem>
            {save && (
              <DropdownMenuItem
                onSelect={() => {
                  window.setTimeout(
                    () =>
                      save(
                        {
                          kind: "step_picture",
                          chat_id: chatId,
                          id: picture.id,
                        },
                        (view) =>
                          openArtifact({
                            id: view.id,
                            version: view.version_id,
                            title: view.title,
                          }),
                      ),
                    0,
                  );
                }}
              >
                Save as Artifact…
              </DropdownMenuItem>
            )}
            {tickets.map(({ reference }) => (
              <DropdownMenuItem
                key={reference}
                onSelect={() => void attach(reference)}
              >
                Attach to {reference}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      <div
        className="chat-picture-original q-scroll"
        ref={scroller}
        tabIndex={0}
        role="region"
        aria-label="Screenshot preview"
        onKeyDown={(event) => keys.current?.(event)}
      >
        {source && picture.width && picture.height ? (
          <ImageStage
            file={{
              id: picture.id,
              display_name: name,
              original_filename: "screenshot.png",
            }}
            size={{ width: picture.width, height: picture.height }}
            fitWidth={picture.height > picture.width * 2.4}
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
    </>
  );
}
