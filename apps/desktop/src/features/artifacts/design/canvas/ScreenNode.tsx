/** One screen on the canvas: its name over its page. */
import {
  memo,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type MouseEvent,
} from "react";
import type { Node, NodeProps } from "@xyflow/react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { Tooltip } from "@/components/ui/tooltip";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { PlaceMarks } from "../../preview-discussion";
import type { DesignTextEdit, DesignValueEdit } from "@/lib/api/design-hand";
import { CommentSurface, type Target } from "../CommentSurface";
import { DesignPins } from "../DesignPins";
import { type Destination, type FrameState } from "../design-model";
import { LivePage } from "./LivePage";
import { ScreenMissing } from "./Missing";
import { ScreenWords } from "../hand/ScreenWords";
import { ScreenValues } from "../tweaks/ScreenValues";
import { WorkContext } from "../work/context";
import { TimeLineContext } from "../versions/context";
import { busy, phaseOf } from "../work/phase";
import { CanvasContext } from "./canvas-context";
import { PicturePaneContext } from "./picture-pane";
import { ScreenMenuRows } from "./screen-menu";
import { useScreenPicture, type ScreenSource } from "./use-screen-picture";

export type ScreenData = {
  item: Destination;
  /** The screen Tab reaches. */
  tab: boolean;
  here: boolean;
  /** Its place in the list, shown from far away in a large Design. */
  number: string | null;
  /** The width of the picture to hold, or none. */
  width: number | null;
  /** What the picture is of, and what stands in until it is there. */
  source: ScreenSource | null;
  earlier: ScreenSource | null;
  live: boolean;
  /** An Agent's new page for it is here, before the version is. */
  handed: boolean;
  /** It arrived while you looked and was not opened yet. */
  unseen: boolean;
  /** Names what a live page draws; it stays loaded while this holds. */
  liveKey: string;
  session: HtmlPreviewSession | null;
  state: FrameState;
  comments: number;
  commenting: boolean;
  marks: PlaceMarks | undefined;
  /** The draft's changes to the words of this screen's page. */
  texts: readonly DesignTextEdit[];
  /** And to the values its controls turn. */
  values: readonly DesignValueEdit[];
};
export type ScreenNodeType = Node<ScreenData, "screen">;

function words(state: FrameState) {
  if (state === "writing") return "Being written";
  if (state === "planned") return "Not written yet";
  // The version before has it, and nothing new was written for it.
  if (state === "kept") return "Not changed";
  return state === "missing" ? "Not written" : "";
}

/** The paper under a dimmed dark screen should match the picture's ground. */
function darkPaper(image: HTMLImageElement) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 1;
  const pixel = canvas.getContext("2d");
  if (!pixel) return null;
  try {
    pixel.drawImage(image, 0, 0, 1, 1, 0, 0, 1, 1);
    const [r = 0, g = 0, b = 0, alpha] = pixel.getImageData(0, 0, 1, 1).data;
    return alpha === 255 && 0.2126 * r + 0.7152 * g + 0.0722 * b < 128
      ? `rgb(${r}, ${g}, ${b})`
      : null;
  } catch {
    return null;
  }
}

function ScreenNodeView({ data }: NodeProps<ScreenNodeType>) {
  const { item, here, state, session, comments, marks } = data;
  const savedOnly = !!useContext(TimeLineContext)?.open;
  // Dimmed while an Agent changes it, until its new page is handed over.
  const work = useContext(WorkContext);
  const changing =
    !savedOnly &&
    !!work?.jobs.some(
      (job) => busy(phaseOf(job)) && job.screens.includes(item.id),
    ) &&
    !data.handed;
  const canvas = useContext(CanvasContext)!;
  const inPane = !!useContext(PicturePaneContext);
  const ready = state === "ready";
  const picture = useScreenPicture(
    data.source,
    item.id,
    data.width,
    data.earlier,
    savedOnly,
  );
  const { unavailable, why, warning } = picture;
  // A picture holds the version's page, so it is not shown over a changed one.
  const outdated = data.texts.length + data.values.length > 0;
  const url = outdated ? null : picture.url;
  const imageRef = useRef<HTMLImageElement>(null);
  useEffect(() => {
    if (!changing || !url) return;
    const image = imageRef.current;
    const page = image?.parentElement;
    if (!image || !page) return;
    const sample = () => {
      const paper = darkPaper(image);
      if (paper) page.style.setProperty("--picture-paper", paper);
    };
    if (image.complete && image.naturalWidth) sample();
    else image.addEventListener("load", sample, { once: true });
    return () => {
      image.removeEventListener("load", sample);
      page.style.removeProperty("--picture-paper");
    };
  }, [changing, url]);
  const [frame, setFrame] = useState<HTMLIFrameElement | null>(null);
  const frameRef = useMemo(() => ({ current: frame }), [frame]);
  /** The page being written in, which stays whatever arrives meanwhile. */
  const [writing, setHeld] = useState<{
    key: string;
    session: HtmlPreviewSession;
  } | null>(null);
  const held = savedOnly ? null : writing;
  const liveKey = held?.key ?? data.liveKey;
  const liveSession = held?.session ?? session;
  /** Where the page of the open screen was right-clicked, in its own pixels. */
  const [pointed, setPointed] = useState<{ x: number; y: number } | null>(null);
  const point = (event: MouseEvent) => {
    const box = frame?.getBoundingClientRect();
    const scale = box ? box.width / item.screen.width || 1 : 1;
    setPointed(
      box &&
        here &&
        frame!.parentElement!.contains(event.target as globalThis.Node)
        ? {
            x: (event.clientX - box.left) / scale,
            y: (event.clientY - box.top) / scale,
          }
        : null,
    );
  };
  // As F2 does: a box for words that cannot be written, then the caret.
  const editText =
    here && pointed && frame && canvas.words
      ? () => {
          canvas.comment?.pick(item, { element: null, ...pointed });
          frame.parentElement?.dispatchEvent(
            new CustomEvent("design-write", {
              bubbles: true,
              detail: pointed,
            }),
          );
        }
      : undefined;
  const { report, warn } = canvas;
  const pictured = url !== null;
  const aboutId = useId();
  // What a screen reader hears after the name.
  const about = [
    item.kind === "state" && `State of ${item.screen.title}`,
    !ready && words(state),
    comments > 0 &&
      `${comments} open ${comments === 1 ? "comment" : "comments"}`,
  ]
    .filter(Boolean)
    .join(", ");
  useEffect(() => {
    if (why === "unsupported") report(item.id, why);
    else
      report(
        item.id,
        unavailable ? "unavailable" : pictured ? "ready" : "none",
      );
  }, [report, item.id, unavailable, why, pictured]);
  useEffect(() => {
    if (warning) warn?.(warning);
  }, [warn, warning]);
  // A page that hangs would stop all of ticketd, and one that leaves by itself
  // would go on doing so, so only the person runs them.
  const heldBack =
    why === "stuck"
      ? "This page stopped responding. Play still runs it."
      : why === "leaves"
        ? "This page leaves by itself. Play still runs it."
        : null;
  const none =
    heldBack ??
    (why === "absent"
      ? "Not available on this computer"
      : unavailable && why === null
        ? "No picture of this screen."
        : null);
  const body = (
    <div
      className="design-screen"
      data-screen={item.id}
      data-here={here || undefined}
      data-busy={changing || undefined}
      onContextMenuCapture={point}
      onKeyDownCapture={() => setPointed(null)}
    >
      <div
        className="design-screen-name"
        data-numbered={data.number ? "" : undefined}
        data-counted={comments > 0 ? "" : undefined}
        data-keep-size=""
      >
        {data.number && (
          <span className="design-screen-number" aria-hidden="true">
            {data.number}
          </span>
        )}
        <Tooltip content={item.title} overflowOnly>
          <b>{item.title}</b>
        </Tooltip>
        {data.unseen && (
          <i className="design-screen-new" role="img" aria-label="New" />
        )}
        {canvas.slots.besideName?.(item.id)}
      </div>
      {/* Apart from the name, so that it stays at the corner in every frame. */}
      <div className="design-screen-end" data-keep-size="">
        {comments > 0 && (
          <span
            className="design-screen-count"
            aria-label={`${comments} open ${comments === 1 ? "comment" : "comments"}`}
          >
            <DesktopIcon name="MessageSquare" size={13} />
            {comments}
          </span>
        )}
        <span className="design-screen-actions" data-float="">
          <DropdownMenu modal={false}>
            <DropdownMenuTrigger asChild>
              <IconButton
                label={`More for ${item.title}`}
                size="icon-compact"
                tabIndex={here ? 0 : -1}
              >
                <DesktopIcon name="MoreHorizontal" />
              </IconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start" rowRadius="segment">
              <ScreenMenuRows item={item} here={here} />
            </DropdownMenuContent>
          </DropdownMenu>
        </span>
      </div>
      <div
        className="design-screen-page"
        data-frame={ready ? undefined : state}
      >
        {url && <img ref={imageRef} src={url} alt="" draggable={false} />}
        {/* A live page stands on the paper by itself. */}
        {!url && !(outdated && data.live) && (
          <span className="design-screen-blank">
            {outdated && !data.live ? (
              <span className="design-screen-words" data-keep-size="">
                {data.values.length ? "Changed" : "Text changed"}
              </span>
            ) : ready && none ? (
              <>
                <DesktopIcon name="Frame" />
                <span
                  className="design-screen-words"
                  data-keep-size=""
                  // A sentence wraps inside its screen, however far away.
                  style={{
                    maxWidth: `calc(${item.screen.width}px / var(--k))`,
                  }}
                >
                  {none}
                </span>
              </>
            ) : state === "ready" || state === "loading" ? (
              <>
                <i />
                <i />
                <i />
              </>
            ) : (
              <>
                {state === "writing" ? (
                  <Spinner size={16} />
                ) : (
                  <DesktopIcon name="Frame" />
                )}
                <span className="design-screen-words" data-keep-size="">
                  {words(state)}
                </span>
              </>
            )}
          </span>
        )}
        {(held || (data.live && ready && !heldBack)) && liveSession && (
          <LivePage
            key={liveKey}
            session={liveSession}
            item={item}
            onFrame={setFrame}
          />
        )}
        {changing && <i className="design-screen-sheen" aria-hidden="true" />}
        <button
          type="button"
          className="design-screen-pick"
          aria-label={item.title}
          aria-describedby={about ? aboutId : undefined}
          aria-current={here || undefined}
          tabIndex={data.tab ? 0 : -1}
        />
        {about && (
          <span id={aboutId} className="sr-only">
            {about}
          </span>
        )}
        {(held || (data.live && ready)) &&
          liveSession &&
          frame &&
          canvas.words && (
            <ScreenWords
              session={liveSession}
              onWriting={(writing) =>
                setHeld(
                  writing && liveSession
                    ? { key: liveKey, session: liveSession }
                    : null,
                )
              }
              frame={frame}
              item={item}
              here={here}
              texts={data.texts}
              board={canvas.words}
            />
          )}
        {data.live && ready && session && frame && (
          <ScreenValues
            session={session}
            frame={frame}
            file={item.location.file}
            values={data.values}
          />
        )}
        {/* The canvas hands a screen its data a moment after its context. */}
        {data.commenting && canvas.comment && here && session && frame && (
          <CommentSurface
            // New words on the page: its parts are asked for again.
            key={[...data.texts, ...data.values]
              .map((edit) => edit.to)
              .join("\n")}
            session={session}
            destination={item}
            frame={frameRef}
            onPick={(target: Target) => canvas.comment!.pick(item, target)}
            onLeave={canvas.comment.leave}
          />
        )}
        {/* A screen an Agent draws keeps its comments while its new page opens. */}
        {marks && (ready || (data.handed && state === "loading")) && (
          <DesignPins
            pins={marks.pins}
            destination={item}
            onOpen={marks.open}
          />
        )}
        {canvas.slots.marks?.(item, { here, frame })}
        {canvas.missing?.has(item.screen.id) && (
          <ScreenMissing missing={canvas.missing.get(item.screen.id)!} />
        )}
      </div>
    </div>
  );
  // Beside the list a Design is a picture: a screen has no menu there.
  if (inPane) return body;
  return (
    <ContextMenuTarget
      label={`${item.title} actions`}
      ring="card"
      menu={() => <ScreenMenuRows item={item} here={here} edit={editText} />}
    >
      {body}
    </ContextMenuTarget>
  );
}

export const ScreenNode = memo(ScreenNodeView, (before, after) =>
  (Object.keys(after.data) as (keyof ScreenData)[]).every(
    (key) => before.data[key] === after.data[key],
  ),
);
