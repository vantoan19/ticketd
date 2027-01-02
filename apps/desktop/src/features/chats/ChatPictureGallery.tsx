import {
  useContext,
  useEffect,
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
import { Tooltip } from "@/components/ui/tooltip";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useOpenArtifact } from "@/features/artifacts/chat/artifact-open";
import { SaveChatFileContext } from "@/features/artifacts/save-as-artifact";
import { ImageStage } from "@/features/attachments/ImageStage";
import { ViewBar, ViewBarGroup } from "@/features/attachments/ViewBar";
import type { ScreenshotPair } from "@/features/tabs/owner-tabs";
import { useIsMobile } from "@/hooks/use-mobile";
import { attachments } from "@/lib/api/attachments";
import {
  ArrowDown,
  ChevronLeft,
  ChevronRight,
  History,
  Image,
  MoreHorizontal,
} from "@/lib/icons";
import {
  useChatClient,
  type LinkedRecord,
  type PictureComparison,
  type StepPicture,
  type TranscriptItem,
} from "./client";
import {
  usePictureSource,
  watchStepPictures,
} from "./step-picture-availability";
import { usePictureComments } from "./PictureComments";
import { stepScreenshots, type StepScreenshot } from "./step-screenshots";

const pageSize = 8;
const clock = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });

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
  pair,
  request = 0,
  active = true,
  links,
  onLoadEarlier,
  loadingEarlier,
  onShowInChat,
  canReview = false,
  onShowDraft,
}: {
  chatId: string;
  items: readonly TranscriptItem[];
  requested: string;
  pair?: ScreenshotPair | undefined;
  request?: number | undefined;
  active?: boolean;
  links: readonly LinkedRecord[];
  onLoadEarlier?: (() => void) | undefined;
  loadingEarlier?: boolean | undefined;
  onShowInChat?: ((step: string, owner: string | null) => void) | undefined;
  canReview?: boolean;
  onShowDraft?: (() => void) | undefined;
}) {
  const entries = useMemo(() => stepScreenshots(items), [items]);
  const newest = entries.at(-1)?.picture.id;
  const initialChoice = !pair && requested === newest ? undefined : requested;
  const [both, setBoth] = useState(true);
  const [lastRequest, setLastRequest] = useState(request);
  const [chosen, setChosen] = useState(initialChoice);
  const region = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    if (active) region.current?.focus({ preventScroll: true });
  }, [active, request]);
  if (request !== lastRequest) {
    setLastRequest(request);
    setChosen(initialChoice);
    setBoth(true);
  }
  const index = entries.findIndex(
    ({ picture }) => picture.id === (chosen ?? newest),
  );
  const entry = entries[index];
  const otherId =
    chosen === pair?.before
      ? pair?.after
      : chosen === pair?.after
        ? pair?.before
        : undefined;
  const other = otherId
    ? entries.find(({ picture }) => picture.id === otherId)?.picture
    : undefined;
  const focusComparison = useRef(false);
  const strip = useRef<HTMLDivElement>(null);
  const focusThumbnail = useRef(false);
  useLayoutEffect(() => {
    if (!active) return;
    const selected = strip.current?.querySelector<HTMLButtonElement>(
      '[aria-pressed="true"]',
    );
    if (focusThumbnail.current) {
      focusThumbnail.current = false;
      selected?.focus({ preventScroll: true });
    }
    const reveal = () =>
      selected?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    reveal();
    if (!strip.current || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(reveal);
    observer.observe(strip.current);
    return () => observer.disconnect();
  }, [active, index]);
  const start = Math.floor(index / pageSize) * pageSize;
  const move = (offset: number) => {
    const next = entries[index + offset];
    if (next) setChosen(next.picture.id);
  };
  const onKey = (event: KeyboardEvent<HTMLElement>) => {
    if (
      event.defaultPrevented ||
      event.target instanceof HTMLTextAreaElement ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey
    )
      return;
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    const offset = event.key === "ArrowLeft" ? -1 : 1;
    if (!entries[index + offset]) return;
    focusThumbnail.current =
      event.target instanceof Node && !!strip.current?.contains(event.target);
    if (
      event.target instanceof HTMLElement &&
      event.target.closest(".chat-picture-original")
    ) {
      region.current?.focus({ preventScroll: true });
    }
    move(offset);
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
        key={JSON.stringify([chatId, entry.picture.id, request])}
        chatId={chatId}
        entry={entry}
        pair={pair}
        other={other}
        both={both}
        showSelected={() => setBoth(false)}
        onControls={(group) => {
          if (!focusComparison.current || !group) return;
          focusComparison.current = false;
          group
            .querySelector<HTMLButtonElement>('[aria-pressed="true"]')
            ?.focus({ preventScroll: true });
        }}
        selectSide={(id) => {
          focusComparison.current =
            id !== undefined ? both || chosen !== id : !both;
          setBoth(!id);
          if (id) setChosen(id);
        }}
        links={links}
        canReview={canReview}
        onShowDraft={onShowDraft}
        onShowInChat={() => onShowInChat?.(entry.step, entry.owner)}
      />
      <footer className="chat-gallery-film">
        {onLoadEarlier && (
          <IconButton
            label="Load earlier"
            size="icon-control"
            busy={loadingEarlier ?? false}
            onClick={onLoadEarlier}
          >
            <History />
          </IconButton>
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
          variant="ghost"
          size="control"
          aria-pressed={chosen === undefined}
          onClick={() => setChosen(undefined)}
        >
          <ArrowDown aria-hidden="true" />
          Newest
        </Button>
      </footer>
    </section>
  );
}

function GalleryOriginal({
  chatId,
  entry,
  pair,
  other,
  both,
  showSelected,
  onControls,
  selectSide,
  links,
  onShowInChat,
  canReview,
  onShowDraft,
}: {
  chatId: string;
  entry: StepScreenshot;
  pair: ScreenshotPair | undefined;
  other: StepPicture | undefined;
  both: boolean;
  showSelected: () => void;
  onControls: (group: HTMLDivElement | null) => void;
  selectSide: (id?: string) => void;
  links: readonly LinkedRecord[];
  onShowInChat: () => void;
  canReview: boolean;
  onShowDraft: (() => void) | undefined;
}) {
  const { picture, name, startedAt } = entry;
  const { source, problem, description, failed } = usePictureSource(
    chatId,
    picture,
    true,
  );
  const comments = usePictureComments(
    canReview
      ? {
          chatId,
          title: name,
          source: { kind: "step", id: picture.id },
          onBegin: showSelected,
          onShowDraft,
        }
      : undefined,
    source,
    true,
  );
  const client = useChatClient();
  const mobile = useIsMobile();
  const [result, setResult] = useState<PictureComparison>(null);
  useEffect(() => {
    if (!pair || !other) return;
    let current = true;
    const stop = watchStepPictures(client, chatId, (ids) => {
      if (!ids?.has(pair.before) || !ids.has(pair.after)) {
        current = false;
        setResult(null);
      }
    });
    void client
      .compareStepPictures(chatId, pair.stepId, pair.before, pair.after)
      .then(
        (comparison) => {
          if (current) setResult(comparison);
        },
        () => {
          if (current) setResult(null);
        },
      );
    return () => {
      current = false;
      stop();
    };
  }, [chatId, client, other, pair]);
  const compare = pair && other && source && result;
  const stacked = compare && both && !mobile;
  const choices = compare && pair && (
    <div className="chat-compare-controls" ref={onControls}>
      <ViewBarGroup label="Compare screenshots">
        {!mobile && (
          <Button
            variant="ghost"
            size="compact"
            aria-pressed={!!stacked}
            onClick={() => selectSide()}
          >
            Both
          </Button>
        )}
        <Button
          variant="ghost"
          size="compact"
          aria-pressed={!stacked && picture.id === pair.before}
          onClick={() => selectSide(pair.before)}
        >
          Before
        </Button>
        <Button
          variant="ghost"
          size="compact"
          aria-pressed={!stacked && picture.id === pair.after}
          onClick={() => selectSide(pair.after)}
        >
          After
        </Button>
      </ViewBarGroup>
    </div>
  );
  const status = useStatusLine();
  const save = useContext(SaveChatFileContext);
  const openArtifact = useOpenArtifact();
  const [attaching, setAttaching] = useState(false);
  const tickets = links.filter((link) => link.kind === "ticket");
  const readOriginal = async () => {
    const bytes = await client.readStepPicture(chatId, picture.id, true);
    if (!bytes.length) throw new Error("The screenshot is unavailable.");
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
  const { viewport, captured_at_ms: capturedAt, theme } = picture.capture ?? {};
  const at = capturedAt === undefined ? startedAt : capturedAt;
  const timestamp = at === null ? null : new Date(at);
  const time =
    timestamp && Number.isFinite(timestamp.getTime())
      ? clock.format(timestamp)
      : null;
  const peerTime = stacked ? other?.capture?.captured_at_ms : undefined;
  const shownTime =
    peerTime !== undefined && capturedAt !== undefined
      ? [Math.min(peerTime, capturedAt), Math.max(peerTime, capturedAt)]
          .map(clock.format)
          .join(" and ")
      : time;
  const timeLabel =
    shownTime &&
    `${capturedAt === undefined ? "Step started" : "Captured"} ${shownTime}`;
  const size = viewport ?? picture;
  const dimensions =
    size.width && size.height ? `${size.width} × ${size.height}` : null;
  const details = [
    picture.width &&
      picture.height &&
      `Image size ${picture.width} × ${picture.height} px`,
    viewport && `Viewport ${dimensions} CSS px`,
    theme && (theme === "dark" ? "Dark theme" : "Light theme"),
  ].filter(Boolean);
  return (
    <>
      <div className="chat-gallery-tools">
        <Tooltip
          content={[name, ...details, timeLabel].filter(Boolean).join(" · ")}
          side="bottom"
          align="start"
          openOnPress
        >
          <span className="chat-gallery-info" tabIndex={0}>
            <strong className="truncate font-medium">{name}</strong>
            <span className="chat-fine truncate" aria-hidden="true">
              {dimensions && <span>{dimensions}</span>}
              {dimensions && shownTime && " · "}
              {shownTime && <span>{shownTime}</span>}
            </span>
            <span className="sr-only">
              {details.map((detail) => (
                <span key={detail}>{detail} </span>
              ))}
              {timestamp && timeLabel && (
                <time dateTime={timestamp.toISOString()}>{timeLabel}</time>
              )}
            </span>
          </span>
        </Tooltip>
        <Button variant="ghost" size="control" onClick={onShowInChat}>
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
        data-editing={comments.editing || undefined}
        ref={scroller}
        tabIndex={0}
        role="region"
        aria-label="Screenshot preview"
        onKeyDown={(event) => keys.current?.(event)}
      >
        {stacked && pair && other && source ? (
          <>
            <div className="chat-compare-stack">
              {[pair.before, pair.after].map((id, index) => (
                <figure key={id}>
                  <figcaption className="chat-fine">
                    {index === 0 ? "Before" : "After"}
                  </figcaption>
                  {id === picture.id ? (
                    <ComparedImage
                      picture={picture}
                      url={source}
                      result={compare}
                      failed={failed}
                    />
                  ) : (
                    <PeerImage
                      chatId={chatId}
                      picture={other}
                      result={compare}
                      onFailure={() => setResult(null)}
                    />
                  )}
                </figure>
              ))}
            </div>
            <ViewBar label="View">
              {choices}
              {comments.control}
            </ViewBar>
          </>
        ) : source && picture.width && picture.height ? (
          <ImageStage
            narrow
            file={{
              id: picture.id,
              display_name: name,
              original_filename: "screenshot.png",
            }}
            size={{ width: picture.width, height: picture.height }}
            fitWidth={picture.height > picture.width * 2.4}
            url={source}
            onError={failed}
            overlay={
              <>
                {compare && (
                  <ChangeOutline picture={picture} result={compare} />
                )}
                {comments.overlay}
              </>
            }
            controls={
              <>
                {choices}
                {comments.control}
              </>
            }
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
      <div className={comments.editing ? "chat-gallery-comment" : undefined}>
        {comments.editor}
      </div>
    </>
  );
}

type Compared = {
  picture: StepPicture;
  result: NonNullable<PictureComparison>;
};

function ChangeOutline({ picture: { width, height }, result }: Compared) {
  if (!width || !height || !result.region) return null;
  const [x, y, w, h] = result.region;
  return (
    <span
      aria-hidden
      className="chat-picture-change"
      style={{
        left: `${(100 * x) / width}%`,
        top: `${(100 * y) / height}%`,
        width: `${(100 * w) / width}%`,
        height: `${(100 * h) / height}%`,
      }}
    />
  );
}

function ComparedImage({
  picture,
  result,
  url,
  failed,
}: Compared & { url: string; failed: () => void }) {
  return (
    <div className="chat-compared-image">
      <img src={url} alt="" draggable={false} onError={failed} />
      <ChangeOutline picture={picture} result={result} />
    </div>
  );
}

function PeerImage({
  chatId,
  picture,
  result,
  onFailure,
}: Compared & { chatId: string; onFailure: () => void }) {
  const { source, problem, failed } = usePictureSource(chatId, picture, true);
  useEffect(() => {
    if (problem) onFailure();
  }, [problem, onFailure]);
  return (
    source && (
      <ComparedImage
        picture={picture}
        result={result}
        url={source}
        failed={failed}
      />
    )
  );
}
