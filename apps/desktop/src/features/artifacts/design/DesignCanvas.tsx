import {
  Fragment,
  useCallback,
  useEffect,
  useRef,
  useState,
  type PointerEvent,
  type ReactNode,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Spinner } from "@/components/ui/spinner";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { PlaceMarks } from "../preview-discussion";
import { CommentSurface, type Target } from "./CommentSurface";
import { PlayFrame, StillFrame } from "./DesignFrame";
import { commentsOn } from "./design-comments";
import { DesignPins } from "./DesignPins";
import { CommentCount } from "./CommentCount";
import {
  fitScale,
  isLargeDesign,
  laneScale,
  lanesOf,
  placesFit,
  shownSteps,
  type Destination,
  type FrameState,
  type Selection,
} from "./design-model";
import { useElementSize, useNearMat } from "./use-design";

type CanvasProps = {
  design: ArtifactDesign;
  destinations: Map<string, Destination>;
  session: HtmlPreviewSession | null;
  selection: Selection;
  /** Give every screen its place in a grid, as while it is written. */
  places?: boolean;
  frameKeyOf?: ((id: string) => string) | undefined;
  zoom: number;
  hand: boolean;
  /** Whether each destination's page can be drawn; every one is by default. */
  frameStateOf?: ((id: string) => FrameState) | undefined;
  onScale: (scale: number) => void;
  onChoose: (id: string) => void;
  onFocusOn: (id: string) => void;
  onReached: (reached: { path: string; query: string; hash: string }) => void;
  onStop: () => void;
  /** Comments on this version; absent where none are read. */
  marks?: PlaceMarks | undefined;
  /** Set in comment mode, where a frame takes picks instead of clicks. */
  comment?:
    | {
        pick: (destination: Destination, target: Target) => void;
        leave: () => void;
      }
    | undefined;
};

const allReady = (): FrameState => "ready";

/** Dragging with the hand tool scrolls the mat. */
function usePan(hand: boolean) {
  const from = useRef<{ x: number; y: number } | null>(null);
  if (!hand) return {};
  return {
    onPointerDown: (event: PointerEvent<HTMLElement>) => {
      from.current = { x: event.clientX, y: event.clientY };
      event.currentTarget.setPointerCapture(event.pointerId);
    },
    onPointerMove: (event: PointerEvent<HTMLElement>) => {
      if (!from.current) return;
      const mat = event.currentTarget;
      mat.scrollLeft -= event.clientX - from.current.x;
      mat.scrollTop -= event.clientY - from.current.y;
      from.current = { x: event.clientX, y: event.clientY };
    },
    onPointerUp: () => (from.current = null),
    onPointerCancel: () => (from.current = null),
  };
}

export function DesignCanvas(props: CanvasProps) {
  const { design, destinations, selection, zoom, hand, onScale } = props;
  const [mat, setMat] = useState<HTMLDivElement | null>(null);
  const scroller = useRef<HTMLDivElement | null>(null);
  const attach = useCallback((element: HTMLDivElement | null) => {
    scroller.current = element;
    setMat(element);
  }, []);
  const size = useElementSize(mat);
  const pan = usePan(hand);
  const { selected, flow, focus, play } = selection;
  const current = destinations.get(selected);
  const map = !focus && !play;
  const grid = map && props.places === true;
  const lanes = map && !grid && isLargeDesign(design);
  const steps = map ? shownSteps(design, flow, selected) : [selected];
  const shown = steps.flatMap((id) => destinations.get(id) ?? []);
  const screen = (current ?? shown[0])?.screen;
  const fitted =
    grid && screen && size.width
      ? placesFit({ ...size, screen, count: design.screens.length })
      : null;
  const scale =
    !screen || !size.width
      ? 0
      : fitted
        ? fitted.scale * zoom
        : lanes
          ? laneScale(size.width, screen.width) * zoom
          : fitScale({
              width: size.width,
              height: size.height,
              screen,
              count: shown.length,
              map,
              play,
            }) * zoom;
  useEffect(() => {
    if (scale) onScale(scale);
  }, [onScale, scale]);
  const measured = size.width > 0;
  // A large Design opens on the lane of the current flow.
  useEffect(() => {
    const mat = scroller.current;
    const lane = mat?.querySelector<HTMLElement>(`[data-flow="${flow ?? ""}"]`);
    if (mat && lane && lanes && measured)
      mat.scrollTop =
        lane.offsetTop - mat.clientHeight / 2 + lane.clientHeight / 2;
  }, [flow, lanes, measured]);
  // Keeps the chosen frame in view in a row or lane wider than the mat.
  useEffect(() => {
    const mat = scroller.current;
    const frame = mat?.querySelector<HTMLElement>("[data-selected]");
    if (!mat || !frame) return;
    const outer = mat.getBoundingClientRect();
    const inner = frame.getBoundingClientRect();
    if (inner.left < outer.left || inner.right > outer.right)
      mat.scrollLeft +=
        inner.left + inner.width / 2 - (outer.left + outer.width / 2);
    if (!lanes && (inner.top < outer.top || inner.bottom > outer.bottom))
      mat.scrollTop +=
        inner.top + inner.height / 2 - (outer.top + outer.height / 2);
  }, [selected, flow, scale, lanes]);

  let content: ReactNode = null;
  if (fitted && screen)
    content = (
      <ul
        className="design-places"
        style={{
          gridTemplateColumns: `repeat(${fitted.columns}, ${screen.width * scale}px)`,
        }}
      >
        {design.screens.map((each) => {
          const item = destinations.get(each.id)!;
          return (
            <Card
              key={each.id}
              {...props}
              mat={mat}
              item={item}
              scale={scale}
              selected={false}
              place
              onPick={() => props.onFocusOn(each.id)}
              thumbnail
            />
          );
        })}
      </ul>
    );
  else if (scale && play && current && props.session)
    content = (
      <div className="design-row-of-frames" data-single="" data-play="">
        <span className="design-stage">
          <PlayFrame
            key={`${props.session.token}/${selection.run}`}
            session={props.session}
            destination={current}
            scale={scale}
            command={selection.command}
            onReached={props.onReached}
            onEscape={props.onStop}
          />
        </span>
      </div>
    );
  else if (scale && lanes)
    content = (
      <div className="design-lanes">
        {lanesOf(design).map((lane) => (
          <section key={lane.id} data-flow={lane.id}>
            <h3 className="design-lane-head">
              {lane.title} <span>{lane.steps.length}</span>
            </h3>
            <ul>
              {lane.steps.map((id) => {
                const item = destinations.get(id);
                return (
                  item && (
                    <Card
                      key={id}
                      {...props}
                      mat={mat}
                      item={item}
                      scale={scale}
                      selected={id === selected && lane.id === (flow ?? "")}
                      onPick={() => props.onFocusOn(id)}
                      thumbnail
                    />
                  )
                );
              })}
            </ul>
          </section>
        ))}
      </div>
    );
  else if (scale)
    content = (
      <ul className="design-row-of-frames" data-single={map ? undefined : ""}>
        {shown.map((item, index) => (
          <Fragment key={item.id}>
            {index > 0 && (
              <li className="design-connector" aria-hidden="true">
                <DesktopIcon name="ArrowRight" />
              </li>
            )}
            <Card
              {...props}
              mat={mat}
              item={item}
              scale={scale}
              number={map ? index + 1 : undefined}
              selected={map && item.id === selected}
              onPick={() => props.onChoose(item.id)}
            />
          </Fragment>
        ))}
      </ul>
    );
  return (
    <div
      ref={attach}
      className="design-mat"
      data-hand={hand || undefined}
      {...pan}
    >
      {content}
    </div>
  );
}

function Card({
  mat,
  session,
  item,
  scale,
  number,
  selected,
  thumbnail = false,
  place = false,
  frameStateOf = allReady,
  frameKeyOf,
  onPick,
  onFocusOn,
  marks,
  comment,
}: CanvasProps & {
  mat: HTMLElement | null;
  item: Destination;
  scale: number;
  number?: number | undefined;
  selected: boolean;
  thumbnail?: boolean;
  /** A place in the grid of a Design being written. */
  place?: boolean;
  onPick: () => void;
}) {
  const card = useRef<HTMLLIElement>(null);
  const near = useNearMat(mat, card);
  const state = frameStateOf(item.id);
  const frame = useRef<HTMLIFrameElement>(null);
  const width = item.screen.width * scale;
  const said = commentsOn(marks?.pins, item.id);
  return (
    <li
      ref={card}
      className="design-card"
      data-frame={place ? state : undefined}
      style={{ width }}
    >
      {number !== undefined && (
        <span
          className="design-name"
          data-selected={selected || undefined}
          aria-hidden="true"
        >
          <span className="design-number">
            {String(number).padStart(2, "0")}
          </span>
          <span className="design-name-title">{item.title}</span>
          {said > 0 && (
            <span className="design-said">
              <DesktopIcon name="MessageSquare" size={12} />
              {said}
            </span>
          )}
        </span>
      )}
      <span className="design-stage" data-selected={selected || undefined}>
        {state === "ready" && session ? (
          <StillFrame
            key={frameKeyOf?.(item.id) ?? session.token}
            session={session}
            destination={item}
            scale={scale}
            loaded={near}
            frame={frame}
          />
        ) : (
          <span
            className="design-frame design-frame-pending"
            style={{ width, height: item.screen.height * scale }}
          >
            {state === "ready" || state === "loading" ? null : place &&
              state === "writing" ? (
              <>
                <Spinner size={16} />
                <i />
                <i />
                <i />
                <span className="sr-only">Being written</span>
              </>
            ) : place && state === "planned" ? (
              <>
                <DesktopIcon name="Frame" />
                <span className="sr-only">Not written yet</span>
              </>
            ) : state === "writing" ? (
              "Being written"
            ) : state === "planned" ? (
              "Not written yet"
            ) : (
              "Not written"
            )}
          </span>
        )}
        {comment && state === "ready" && session && near ? (
          <CommentSurface
            session={session}
            destination={item}
            scale={scale}
            frame={frame}
            onPick={(target) => comment.pick(item, target)}
            onLeave={comment.leave}
          />
        ) : (
          (!place || state === "ready") && (
            <button
              type="button"
              className="design-pick"
              aria-label={item.title}
              aria-current={selected || undefined}
              onClick={onPick}
              onDoubleClick={() => onFocusOn(item.id)}
            />
          )
        )}
        {marks && !comment && !thumbnail && state === "ready" && (
          <DesignPins
            pins={marks.pins}
            destination={item.id}
            onOpen={marks.open}
          />
        )}
      </span>
      {thumbnail && !place && said > 0 && <CommentCount count={said} />}
      {thumbnail && (
        <span
          className="design-thumb-name"
          aria-hidden={!place || state === "ready" || undefined}
        >
          {item.title}
        </span>
      )}
    </li>
  );
}
