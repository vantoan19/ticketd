/**
 * The canvas itself: the screens, their section titles and the zoom button, and
 * what the wheel and the pointer do. Where the camera is belongs to `useCamera`.
 * A move renders none of it: what follows the view watches the camera.
 * The screens never take the pointer's events for themselves, so Ctrl and wheel
 * zooms and a drag moves you wherever it starts.
 */
import {
  type CSSProperties,
  Fragment,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type MouseEvent,
  type PointerEvent,
} from "react";
import {
  ReactFlow,
  useStore,
  useStoreApi,
  ViewportPortal,
  type Node,
  type NodeProps,
} from "@xyflow/react";
import "@xyflow/react/dist/base.css";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { MAX_ZOOM, MIN_ZOOM, type View } from "./camera";
import {
  ROW_GAP,
  type PlacedNote,
  type PlacedScreen,
  type PlacedTitle,
} from "./arrange";
import type { CanvasSlots } from "./canvas-context";
import { EditableText, type Editing } from "../hand/EditableText";
import { ADDED, type HandSurface } from "../hand/use-hand-canvas";
import { ScreenNode, type ScreenData } from "./ScreenNode";
import type { Camera } from "./use-camera";
import { keepSize } from "./use-keep-size";
import "@/features/whiteboards/whiteboards.css";

/** A press that moves this far is a drag. */
const DRAG = 5;
/** A screen narrower than this on the glass is small: titles step back. */
const SMALL = 110;
/** From further away the arrows' tips would lie over the screens. */
const TINY = 0.064;
/** The room a screen's number needs between two rows, on the glass. */
const NUMBER_ROOM = 13;
/** And a screen's name, which is set in a taller strip. */
const NAME_ROOM = 18;
/**
 * How far the zoom runs before edges are sized again while it moves: sizing them
 * restyles every screen, which is too much for each frame. What must keep its
 * exact size says so (`keepSize`).
 */
const RESIZE = 1.25;
/** A screen narrower than this has no room for its count beside its number. */
const CRAMPED = 64;

/** More room than any box asks for: where nothing stands near. */
const FREE = 100000;

/**
 * The room a box has, in canvas units, for canvas.css to compare. Every one is
 * always given, so the stylesheet needs no value to fall back on.
 */
function roomOf(rooms: Record<string, number | undefined>) {
  const style: Record<string, string> = {};
  for (const [name, room] of Object.entries(rooms))
    style[name] = `${room ?? FREE}px`;
  return style as CSSProperties;
}

type TitleData = {
  title: string;
  above: number | undefined;
  across: number | undefined;
  /** Focus reaches it, to move and name it by keyboard. */
  editable: boolean;
  editing: Editing | null;
};
type TitleNodeType = Node<TitleData, "title">;

function TitleNode({ data }: NodeProps<TitleNodeType>) {
  return (
    <h3
      className="design-section-title"
      data-keep-size="k"
      style={
        {
          ...roomOf({ "--title-across": data.across }),
          // A plain number: the title's size is worked out from it.
          "--title-above": data.above ?? FREE,
        } as CSSProperties
      }
      tabIndex={data.editable ? 0 : undefined}
    >
      {data.editing ? (
        <EditableText editing={data.editing} line label="Section title" />
      ) : (
        data.title
      )}
    </h3>
  );
}

type NoteNodeType = Node<
  {
    text: string;
    fit: number;
    room: number | undefined;
    under: number | undefined;
    underTitle: number | undefined;
    editing: Editing | null;
  },
  "note"
>;

/** Text only, never read as HTML. Focus is how it is selected. */
function NoteNode({ data }: NodeProps<NoteNodeType>) {
  return (
    <div
      className="design-note"
      data-keep-size="k"
      style={
        {
          "--note-fit": data.fit,
          ...roomOf({
            "--note-room": data.room,
            "--note-under": data.under,
            "--note-under-title": data.underTitle,
          }),
        } as CSSProperties
      }
      role="note"
      aria-label={`Note: ${data.text}`}
      tabIndex={0}
    >
      {data.editing ? (
        <EditableText editing={data.editing} label="Note" />
      ) : (
        data.text
      )}
    </div>
  );
}

type CanvasNode = Node<ScreenData, "screen"> | TitleNodeType | NoteNodeType;

const same = (a: object, b: object) =>
  Object.keys(a).length === Object.keys(b).length &&
  Object.entries(a).every(
    ([key, value]) => (b as Record<string, unknown>)[key] === value,
  );

/** Each node stays the same object until something about it changes. */
function useKeptNodes(nodes: CanvasNode[]) {
  const [before] = useState(() => new Map<string, CanvasNode>());
  const [list, setList] = useState<CanvasNode[]>([]);
  const kept = nodes.map((node) => {
    const old = before.get(node.id);
    if (
      old &&
      old.zIndex === node.zIndex &&
      old.width === node.width &&
      old.height === node.height &&
      same(old.position, node.position) &&
      same(old.style ?? {}, node.style ?? {}) &&
      same(old.data, node.data)
    )
      return old;
    before.set(node.id, node);
    return node;
  });
  const changed =
    kept.length !== list.length || kept.some((node, i) => node !== list[i]);
  if (changed) setList(kept);
  return changed ? kept : list;
}

/**
 * Shows each view on the canvas element itself: the desk's dots, what is hidden
 * from far away, and the sizes that are kept. Nothing is rendered for it.
 */
function painter(element: HTMLElement, screenWidth: number) {
  let sized = 0;
  let zoomed = 0;
  return ({ x, y, z }: View, moving: boolean) => {
    let dot = 24 * z;
    while (dot < 16) dot *= 2;
    while (dot > 34) dot /= 2;
    const drawn = z * screenWidth;
    element.toggleAttribute("data-small", drawn < SMALL);
    element.toggleAttribute("data-cramped", drawn < CRAMPED);
    element.toggleAttribute("data-tiny", z < TINY);
    element.toggleAttribute("data-packed", ROW_GAP * z < NUMBER_ROOM);
    element.toggleAttribute("data-crowded", ROW_GAP * z < NAME_ROOM);
    element.toggleAttribute("data-moving", moving);
    element.dataset.zoom = String(Math.round(z * 100));
    element.style.backgroundSize = `${dot}px ${dot}px`;
    element.style.backgroundPosition = `${x}px ${y}px`;
    if (!moving || z > sized * RESIZE || z * RESIZE < sized) {
      sized = z;
      element.style.setProperty("--k", String(1 / z));
    }
    if (z !== zoomed) {
      zoomed = z;
      keepSize(element, z);
    }
  };
}

/** Takes React Flow's viewport along, without rendering it. */
function Follow({ watch }: { watch: Camera["watch"] }) {
  const store = useStoreApi();
  const panZoom = useStore((state) => state.panZoom);
  useLayoutEffect(
    () =>
      watch(({ x, y, z }) => {
        panZoom?.syncViewport({ x, y, zoom: z });
        store.setState({ transform: [x, y, z] });
      }),
    [watch, panZoom, store],
  );
  return null;
}

function Percent({ camera }: { camera: Camera }) {
  return useSyncExternalStore(
    camera.watch,
    () => `${Math.round((camera.viewNow()?.z ?? 1) * 100)}%`,
  );
}

const NO_EDGES: never[] = [];
const PRO = { hideAttribution: true };
const SEEN = { pointerEvents: "all" } as const;
const NODE_TYPES = { screen: ScreenNode, title: TitleNode, note: NoteNode };
/** What a press on does not count as a press on the empty desk. */
const ON_THE_DESK = ".design-note, .design-section-title";

/** Whether something from `from` up to the canvas has more than it shows. */
function scrolls(from: Element, canvas: Element) {
  for (let at: Element | null = from; at && at !== canvas;) {
    const down = at.scrollHeight > at.clientHeight;
    const across = at.scrollWidth > at.clientWidth;
    if (down || across) {
      const { overflowX, overflowY } = getComputedStyle(at);
      if (
        (down && /auto|scroll/.test(overflowY)) ||
        (across && /auto|scroll/.test(overflowX))
      )
        return true;
    }
    at = at.parentElement;
  }
  return false;
}

export function CanvasSurface({
  camera,
  screens,
  titles,
  notes,
  dataOf,
  slots,
  onSpace,
  hand,
  onPicture,
}: {
  camera: Camera;
  screens: PlacedScreen[];
  titles: PlacedTitle[];
  notes: PlacedNote[];
  dataOf: (id: string) => ScreenData;
  slots: CanvasSlots;
  /** Space is held, so a drag moves even over a surface that would take it. */
  onSpace: boolean;
  /** Arranging by hand, where this Design allows it. */
  hand: HandSurface;
  /**
   * The canvas is a picture: it takes no wheel, drag or hover, and a click opens
   * the screen under it, or all screens.
   */
  onPicture?: ((screen: string | null) => void) | undefined;
}) {
  const root = useRef<HTMLDivElement>(null);
  const [panning, setPanning] = useState(false);
  const dragged = useRef(false);
  const pointer = useRef({ x: -1, y: -1 });
  const { rest, here, watch } = camera;
  const latest = useRef(camera);
  useEffect(() => {
    latest.current = camera;
  });

  // The wheel moves, and with Ctrl or a pinch it zooms to the pointer. React's
  // own wheel listener cannot stop the browser from scrolling or zooming.
  const still = !!onPicture;
  useEffect(() => {
    const element = root.current;
    // A picture lets the wheel pass.
    if (!element || still) return;
    const wheel = (event: WheelEvent) => {
      const target = event.target as Element;
      const zooms = event.ctrlKey || event.metaKey;
      // A panel over the canvas scrolls its own list.
      if (target.closest(".canvas-panel")) return;
      // So does whatever else has something to scroll, such as a thread or the
      // time line, up to its end. Over anything else the canvas moves.
      if (!zooms && scrolls(target, element)) return;
      event.preventDefault();
      event.stopPropagation();
      if (zooms) {
        const box = element.getBoundingClientRect();
        latest.current.zoomAt(
          { x: event.clientX - box.left, y: event.clientY - box.top },
          Math.exp(
            -event.deltaY * (Math.abs(event.deltaY) < 50 ? 0.01 : 0.002),
          ),
        );
      } else
        latest.current.panBy(
          -(event.shiftKey ? event.deltaY : event.deltaX),
          event.shiftKey ? 0 : -event.deltaY,
        );
    };
    element.addEventListener("wheel", wheel, {
      passive: false,
      capture: true,
    });
    return () => element.removeEventListener("wheel", wheel, { capture: true });
  }, [still]);

  const press = (event: PointerEvent<HTMLDivElement>) => {
    dragged.current = false;
    if (still) return;
    const target = event.target as Element;
    const middle = event.button === 1;
    if (!middle) {
      if (event.button !== 0) return;
      if (!onSpace && target.closest("[data-float], .design-comment")) return;
      // A screen's name, a title or a note is picked up instead.
      if (!onSpace && hand.press(event, () => (dragged.current = true))) return;
    }
    if (middle) event.preventDefault();
    const element = event.currentTarget;
    let last = { x: event.clientX, y: event.clientY };
    const start = last;
    let moving = false;
    const move = (to: globalThis.PointerEvent) => {
      // The release was lost, such as to a menu: nothing is held any more.
      if (!to.buttons) return end();
      if (
        !moving &&
        Math.hypot(to.clientX - start.x, to.clientY - start.y) < DRAG
      )
        return;
      if (!moving) {
        moving = true;
        dragged.current = true;
        setPanning(true);
        element.setPointerCapture?.(to.pointerId);
      }
      latest.current.panBy(to.clientX - last.x, to.clientY - last.y);
      last = { x: to.clientX, y: to.clientY };
    };
    const end = () => {
      element.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
      setPanning(false);
    };
    element.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
  };

  const click = (event: MouseEvent) => {
    // A drag ends in a click, which means nothing.
    if (dragged.current) {
      dragged.current = false;
      return;
    }
    const target = event.target as Element;
    // React bubbles a menu's clicks up to here, though it floats outside.
    if (!event.currentTarget.contains(target)) return;
    if (target.closest("[data-float], .design-comment")) return;
    const id = target.closest("[data-screen]")?.getAttribute("data-screen");
    if (onPicture) onPicture(id ?? null);
    else if (id) {
      if (id !== here) camera.openScreen(id);
    } else if (target.closest(ON_THE_DESK)) {
      // WebKit gives a clicked element no focus.
      if (!target.closest("[contenteditable]"))
        target.closest<HTMLElement>(ON_THE_DESK)?.focus({
          preventScroll: true,
        });
    } else if (here) camera.allScreens();
  };

  /** A screen lights up when the pointer moves onto it, never otherwise. */
  const light = (screen: Element | null) => {
    for (const lit of root.current?.querySelectorAll("[data-hover]") ?? [])
      if (lit !== screen) lit.removeAttribute("data-hover");
    screen?.setAttribute("data-hover", "");
  };
  const hover = (event: PointerEvent) => {
    if (still) return;
    const { clientX: x, clientY: y } = event;
    // Content that moved under a resting pointer reports the same place.
    if (x === pointer.current.x && y === pointer.current.y) return;
    pointer.current = { x, y };
    if (event.buttons) return;
    const target = event.target as Element;
    const screen = target.closest("[data-screen]");
    light(screen);
    const element = root.current!;
    element.dataset.at = screen
      ? screen.getAttribute("data-screen") === here
        ? ""
        : "screen"
      : here && !target.closest(`[data-float], ${ON_THE_DESK}`)
        ? "out"
        : "";
  };

  const nodes = useKeptNodes(
    rest
      ? [
          ...titles.map((title) => ({
            id: `title:${title.id}`,
            type: "title" as const,
            position: { x: title.x, y: title.y },
            width: 1,
            height: 1,
            // A title is picked up and written, so the pointer has to find it.
            style: SEEN,
            data: {
              title: title.title,
              above: title.above,
              across: title.across,
              editable: hand.editable,
              editing:
                hand.editing?.node === `title:${title.id}`
                  ? hand.editing
                  : null,
            },
          })),
          ...screens.map((screen, at) => {
            const data = dataOf(screen.id);
            return {
              id: screen.id,
              type: "screen" as const,
              position: { x: screen.x, y: screen.y },
              width: screen.width,
              height: screen.height,
              data,
              // A pin hangs over the screen beside it, so its own screen is
              // drawn above that one, and above those that follow.
              zIndex: data.comments > 0 ? screens.length - at : 0,
              // Nodes that neither drag nor select would let the pointer through.
              style: { ...SEEN, ...roomOf({ "--above": screen.above }) },
            };
          }),
          ...notes.map((note) => ({
            id: `note:${note.id}`,
            type: "note" as const,
            position: { x: note.x, y: note.y },
            width: note.width,
            height: note.height,
            data: {
              text: note.text,
              fit: note.fit,
              room: note.room,
              under: note.under,
              underTitle: note.underTitle,
              editing:
                hand.editing?.node === `note:${note.id}` ? hand.editing : null,
            },
            style: SEEN,
          })),
        ]
      : [],
  );

  const screenWidth = screens[0]?.width ?? 390;
  useLayoutEffect(
    () => watch(painter(root.current!, screenWidth)),
    [watch, screenWidth],
  );

  return (
    <div
      ref={root}
      className="design-canvas"
      data-open={here ? "" : undefined}
      role="group"
      aria-label={`Canvas, ${screens.length} ${screens.length === 1 ? "screen" : "screens"}`}
      data-picture={still ? "" : undefined}
      data-space={onSpace ? "" : undefined}
      data-panning={panning ? "" : undefined}
      data-hand={hand.editable ? "" : undefined}
      onDoubleClick={hand.doubleClick}
      onContextMenu={hand.contextMenu}
      onPointerDown={press}
      onPointerMove={hover}
      onPointerLeave={() => light(null)}
      onClick={click}
    >
      {rest && (
        <ReactFlow
          nodes={nodes}
          edges={NO_EDGES}
          nodeTypes={NODE_TYPES}
          // Only where it starts: `Follow` takes it from there.
          defaultViewport={{ x: rest.x, y: rest.y, zoom: rest.z }}
          minZoom={MIN_ZOOM}
          maxZoom={MAX_ZOOM}
          panOnDrag={false}
          panOnScroll={false}
          zoomOnScroll={false}
          zoomOnPinch={false}
          zoomOnDoubleClick={false}
          preventScrolling={false}
          nodesDraggable={false}
          nodesConnectable={false}
          nodesFocusable={false}
          elementsSelectable={false}
          selectionKeyCode={null}
          deleteKeyCode={null}
          panActivationKeyCode={null}
          zoomActivationKeyCode={null}
          disableKeyboardA11y
          proOptions={PRO}
        >
          <Follow watch={watch} />
          {slots.between && (
            <ViewportPortal>
              {slots.between.map((part, index) => (
                <Fragment key={index}>{part(screens)}</Fragment>
              ))}
            </ViewportPortal>
          )}
        </ReactFlow>
      )}
      {rest && !still && (
        <div className="wb-float wb-zoom design-zoom" data-float="">
          <DropdownMenu modal={false}>
            <DropdownMenuTrigger asChild>
              <button type="button" className="wb-percent" aria-label="Zoom">
                <Percent camera={camera} />
              </button>
            </DropdownMenuTrigger>
            <DropdownMenuContent side="top" align="start">
              <DropdownMenuItem onSelect={() => camera.zoomBy(1.25)}>
                Zoom in
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => camera.zoomBy(0.8)}>
                Zoom out
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={() => camera.zoomBy(1 / camera.viewNow()!.z)}
              >
                Real size
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem onSelect={() => camera.fit()}>
                All screens
              </DropdownMenuItem>
              {hand.editable && <DropdownMenuSeparator />}
              {hand.editable &&
                ADDED.map(({ label, kind }) => (
                  <DropdownMenuItem
                    key={kind}
                    onSelect={() => hand.addInView(kind)}
                  >
                    {label}
                  </DropdownMenuItem>
                ))}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      )}
      {slots.bottomLeft}
      {slots.bottomCenter}
      {slots.overRight}
    </div>
  );
}
