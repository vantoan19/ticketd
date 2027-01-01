/** One screen on the canvas: its name over its page. */
import { memo, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { Node, NodeProps } from "@xyflow/react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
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
import {
  frameSource,
  type Destination,
  type FrameState,
} from "../design-model";
import { ScreenWords } from "../hand/ScreenWords";
import { ScreenValues } from "../tweaks/ScreenValues";
import { CanvasContext } from "./canvas-context";
import { useScreenPicture } from "./use-screen-picture";

export type ScreenData = {
  item: Destination;
  here: boolean;
  /** Its place in the list, shown from far away in a large Design. */
  number: string | null;
  /** The width of the picture to hold, or none. */
  width: number | null;
  live: boolean;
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
  return state === "missing" ? "Not written" : "";
}

/** A live page over the picture, which shows once it has drawn. */
function LivePage({
  session,
  item,
  onFrame,
}: {
  session: HtmlPreviewSession;
  item: Destination;
  onFrame: (frame: HTMLIFrameElement | null) => void;
}) {
  const [source] = useState(() => frameSource(session, item.location));
  const [drawn, setDrawn] = useState(false);
  const pending = useRef(0);
  useEffect(() => () => cancelAnimationFrame(pending.current), []);
  return (
    <iframe
      ref={onFrame}
      className="design-page"
      data-drawn={drawn || undefined}
      src={source}
      aria-label={item.title}
      sandbox="allow-scripts allow-same-origin"
      // A page on the canvas stays silent.
      allow="autoplay 'none'"
      referrerPolicy="no-referrer"
      // Nobody scrolls a page here, and a scroll bar would take room that the
      // picture does not, so the text would wrap anew as the page turns live.
      scrolling="no"
      tabIndex={-1}
      aria-hidden="true"
      inert
      onLoad={() => {
        // Loaded is not yet drawn: the page shows two frames later.
        pending.current = requestAnimationFrame(() => {
          pending.current = requestAnimationFrame(() => setDrawn(true));
        });
      }}
    />
  );
}

function ScreenNodeView({ data }: NodeProps<ScreenNodeType>) {
  const { item, here, state, session, comments, marks } = data;
  const canvas = useContext(CanvasContext)!;
  const ready = state === "ready";
  const picture = useScreenPicture(
    ready ? canvas.pictures : null,
    item.id,
    data.width,
  );
  const { unavailable } = picture;
  // A picture holds the version's page, so it is not shown over a changed one.
  const outdated = data.texts.length + data.values.length > 0;
  const url = outdated ? null : picture.url;
  const [frame, setFrame] = useState<HTMLIFrameElement | null>(null);
  const frameRef = useMemo(() => ({ current: frame }), [frame]);
  const { report } = canvas;
  const pictured = url !== null;
  useEffect(() => {
    report(item.id, unavailable ? "unavailable" : pictured ? "ready" : "none");
  }, [report, item.id, unavailable, pictured]);
  return (
    <div
      className="design-screen"
      data-screen={item.id}
      data-here={here || undefined}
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
              <IconButton label={`More for ${item.title}`} size="icon-compact">
                <DesktopIcon name="MoreHorizontal" />
              </IconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {!here && (
                <DropdownMenuItem onSelect={() => canvas.open(item.id)}>
                  <DesktopIcon name="Maximize2" />
                  Open
                </DropdownMenuItem>
              )}
              {canvas.comment && (
                <DropdownMenuItem
                  onSelect={() => canvas.comment!.start(item.id)}
                >
                  <DesktopIcon name="MessageSquarePlus" />
                  Comment
                </DropdownMenuItem>
              )}
              {canvas.move && (
                <DropdownMenuItem onSelect={() => canvas.move!(item.id)}>
                  <DesktopIcon name="Move" />
                  Move
                </DropdownMenuItem>
              )}
              {canvas.play && (
                <DropdownMenuItem onSelect={() => canvas.play!(item.id)}>
                  <DesktopIcon name="Play" />
                  Play from here
                </DropdownMenuItem>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
        </span>
      </div>
      <div
        className="design-screen-page"
        data-frame={ready ? undefined : state}
      >
        {url && <img src={url} alt="" draggable={false} />}
        {/* A live page stands on the paper by itself. */}
        {!url && !(outdated && data.live) && (
          <span className="design-screen-blank">
            {outdated && !data.live ? (
              <span className="design-screen-words" data-keep-size="">
                {data.values.length ? "Changed" : "Text changed"}
              </span>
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
        {data.live && ready && session && (
          <LivePage
            key={data.liveKey}
            session={session}
            item={item}
            onFrame={setFrame}
          />
        )}
        <button
          type="button"
          className="design-screen-pick"
          aria-label={item.title}
          aria-current={here || undefined}
        />
        {data.live && ready && session && frame && canvas.words && (
          <ScreenWords
            session={session}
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
        {data.commenting && here && session && frame && (
          <CommentSurface
            // New words on the page: its parts are asked for again.
            key={[...data.texts, ...data.values]
              .map((edit) => edit.to)
              .join("\n")}
            session={session}
            destination={item}
            frame={frameRef}
            onPick={(target: Target) => canvas.comment!.pick(item, target)}
            onLeave={canvas.comment!.leave}
          />
        )}
        {marks && ready && (
          <DesignPins
            pins={marks.pins}
            destination={item.id}
            onOpen={marks.open}
          />
        )}
        {canvas.slots.marks?.(item)}
      </div>
    </div>
  );
}

export const ScreenNode = memo(ScreenNodeView, (before, after) =>
  (Object.keys(after.data) as (keyof ScreenData)[]).every(
    (key) => before.data[key] === after.data[key],
  ),
);
