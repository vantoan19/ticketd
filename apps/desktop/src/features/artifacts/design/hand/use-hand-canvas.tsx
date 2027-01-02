/**
 * Arranging by hand on the canvas: drag a screen by its name, or a section title
 * or a note; move the same by keyboard; write titles and notes where they stand.
 * While something moves only its own element is moved, and the canvas draws again
 * once, when it is let go.
 */
import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
} from "react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type {
  DesignEdit,
  DesignTextEdit,
  DesignValueEdit,
  DesignWords,
} from "@/lib/api/design-hand";
import type { arrange } from "../canvas/arrange";
import type { Camera } from "../canvas/use-camera";
import { destinationsOf } from "../design-model";
import type { Editing } from "./EditableText";
import {
  freeId,
  pageName,
  pinPage,
  snap,
  type Point,
  type Thing,
} from "./model";
import "./hand.css";

export type HandBoard = {
  /** Things may be moved, named and added. */
  editable: boolean;
  /** Keeps one step of the draft. */
  keep: (edits: DesignEdit[]) => void;
  undo: () => void;
  redo: () => void;
  /** Shows a new title or note that is still being written; null takes it back. */
  propose: (edits: DesignEdit[] | null) => void;
  /** The words on a screen may be changed. */
  writable: boolean;
  /** The words of screens the draft has changed. */
  texts: readonly DesignTextEdit[];
  /** The values of controls the draft has set. */
  values: readonly DesignValueEdit[];
  /** Whether the words at `address` on a screen can be changed in place. */
  ask: (screen: string, words: string, address: string) => Promise<DesignWords>;
};

type Kind = "note" | "section";
/** What can be added by hand, in the desk's menu and the zoom menu. */
export const ADDED: { kind: Kind; label: string }[] = [
  { kind: "note", label: "Add a note" },
  { kind: "section", label: "Add a section title" },
];

/** A press that moves this far is a drag. */
const DRAG = 5;
/** How near the canvas' edge a drag makes the canvas follow. */
const EDGE = 40;
const FOLLOW = 14;
const STEP = 8;
const STRIDE = 80;
const FARTHEST = 100_000;

type Laid = ReturnType<typeof arrange>;
type Moved = { thing: Thing; id: string; node: string };

const within = ({ x, y }: Point) => ({
  x: Math.max(-FARTHEST, Math.min(FARTHEST, Math.round(x))),
  y: Math.max(-FARTHEST, Math.min(FARTHEST, Math.round(y))),
});

/** What a canvas node is, from the ID React Flow gives it. */
function movedOf(node: string): Moved {
  const [, kind, id] = /^(title|note):(.*)$/.exec(node) ?? [];
  if (kind === "title") return { thing: "section", id: id!, node };
  if (kind === "note") return { thing: "note", id: id!, node };
  return { thing: "screen", id: node, node };
}

const nodeElement = (root: Element | null, node: string) =>
  [...(root?.querySelectorAll<HTMLElement>(".react-flow__node") ?? [])].find(
    (each) => each.dataset.id === node,
  );

function put(element: HTMLElement | undefined, at: Point) {
  if (element) element.style.transform = `translate(${at.x}px, ${at.y}px)`;
}

export function useHandCanvas({
  hand,
  design,
  page,
  laid,
  camera,
  root,
}: {
  hand: HandBoard | undefined;
  design: ArtifactDesign;
  page: string;
  laid: Laid;
  camera: Camera;
  root: HTMLElement | null;
}) {
  const editable = !!hand?.editable;
  const [editing, setEditing] = useState<Editing | null>(null);
  const [announced, setAnnounced] = useState("");
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    at: Point;
  } | null>(null);
  /** A move by keyboard that is not kept yet. */
  const keyed = useRef<(Moved & { from: Point; at: Point }) | null>(null);
  /** Whether a screen was open at the first press of a double-click. */
  const wasHere = useRef(false);
  const latest = useRef({ hand, design, page, laid, camera, root });
  useEffect(() => {
    latest.current = { hand, design, page, laid, camera, root };
  });
  const stopDrag = useRef<() => void>(undefined);
  useEffect(() => () => stopDrag.current?.(), []);

  const standing = (moved: Moved) => {
    const { laid } = latest.current;
    const among =
      moved.thing === "screen"
        ? laid.screens
        : moved.thing === "note"
          ? laid.notes
          : laid.titles;
    return among.find((each) => each.id === moved.id);
  };
  const title = (moved: Moved) =>
    moved.thing === "screen"
      ? (destinationsOf(latest.current.design).get(moved.id)?.title ?? "")
      : moved.thing === "note"
        ? "Note"
        : "Section title";

  /** The place of everything on the page first, then what the person did. */
  const pinned = () => {
    const { design, page, laid } = latest.current;
    return pinPage(design, page, laid);
  };
  const keepMove = (moved: Moved, from: Point, to: Point) => {
    if (from.x === to.x && from.y === to.y) return false;
    const { edits, titled } = pinned();
    const id = (moved.thing === "section" && titled.get(moved.id)) || moved.id;
    latest.current.hand!.keep([
      ...edits,
      {
        kind: "move",
        thing: moved.thing,
        id,
        from: within(from),
        to: within(to),
      },
    ]);
    return true;
  };

  const drag = (
    event: PointerEvent<HTMLElement>,
    moved: Moved,
    element: HTMLElement,
    dragged: () => void,
  ) => {
    const item = standing(moved);
    if (!item) return;
    const surface = event.currentTarget;
    const from = { x: item.x, y: item.y };
    const height = element.style.zIndex;
    const start = { x: event.clientX, y: event.clientY };
    /** The canvas point under the pointer, wherever the view is by now. */
    const under = (pointer: Point) => {
      const box = surface.getBoundingClientRect();
      const view = latest.current.camera.viewNow()!;
      return {
        x: (pointer.x - box.left - view.x) / view.z,
        y: (pointer.y - box.top - view.y) / view.z,
      };
    };
    const grabbed = under(start);
    let pointer = start;
    let free = false;
    let at = from;
    let moving = false;
    let frame = 0;
    const place = () => {
      const now = under(pointer);
      const to = {
        x: from.x + now.x - grabbed.x,
        y: from.y + now.y - grabbed.y,
      };
      const { laid, camera } = latest.current;
      at = within(
        free
          ? to
          : snap(
              to,
              laid.screens.filter((each) => each.id !== moved.node),
              camera.viewNow()!.z,
            ),
      );
      put(element, at);
    };
    /** At the canvas' edge it follows the pointer. */
    const follow = () => {
      const box = surface.getBoundingClientRect();
      const push = (near: number, far: number) =>
        near < EDGE
          ? Math.min(1, (EDGE - near) / EDGE) * FOLLOW
          : far < EDGE
            ? -Math.min(1, (EDGE - far) / EDGE) * FOLLOW
            : 0;
      const dx = box.width
        ? push(pointer.x - box.left, box.right - pointer.x)
        : 0;
      const dy = box.height
        ? push(pointer.y - box.top, box.bottom - pointer.y)
        : 0;
      if (dx || dy) {
        latest.current.camera.panBy(dx, dy);
        place();
      }
      frame = requestAnimationFrame(follow);
    };
    const move = (to: globalThis.PointerEvent) => {
      // The release was lost: nothing is held any more.
      if (!to.buttons) return cancel();
      pointer = { x: to.clientX, y: to.clientY };
      free = to.altKey;
      if (!moving) {
        if (Math.hypot(pointer.x - start.x, pointer.y - start.y) < DRAG) return;
        moving = true;
        dragged();
        element.dataset.dragging = "";
        element.style.zIndex = "1000";
        surface.setPointerCapture?.(to.pointerId);
        frame = requestAnimationFrame(follow);
      }
      place();
    };
    const end = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", escape, true);
      cancelAnimationFrame(frame);
      delete element.dataset.dragging;
      element.style.zIndex = height;
      stopDrag.current = undefined;
    };
    const cancel = () => {
      end();
      put(element, from);
    };
    const up = () => {
      end();
      if (moving && !keepMove(moved, from, at)) put(element, from);
    };
    const escape = (key: globalThis.KeyboardEvent) => {
      if (key.key !== "Escape") return;
      key.preventDefault();
      key.stopPropagation();
      cancel();
    };
    stopDrag.current = cancel;
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", escape, true);
  };

  /** True when the press is for a thing on the canvas, not for moving around. */
  const press = (event: PointerEvent<HTMLElement>, dragged: () => void) => {
    if (event.detail <= 1) wasHere.current = !!latest.current.camera.here;
    if (!editable || event.button !== 0) return false;
    const target = event.target as Element;
    if (target.closest("[contenteditable]")) return true;
    if (target.closest("button, [data-float], .design-comment")) return false;
    const handle = target.closest(
      ".design-screen-name, .design-section-title, .design-note",
    );
    const element = handle?.closest<HTMLElement>(".react-flow__node");
    if (!element?.dataset.id) return false;
    // A drag selects no words, and the keys stay with the viewer.
    event.preventDefault();
    latest.current.root?.focus({ preventScroll: true });
    drag(event, movedOf(element.dataset.id), element, dragged);
    return true;
  };

  /** Writes a title or a note that stands already. */
  const edit = (moved: Moved) => {
    const { design, laid } = latest.current;
    const note = design.notes.find((each) => each.id === moved.id);
    const section = design.sections.find((each) => each.id === moved.id);
    const words =
      moved.thing === "note"
        ? note?.text
        : (section?.title ??
          laid.titles.find((each) => each.id === moved.id)?.title);
    if (words === undefined) return;
    setEditing({
      node: moved.node,
      words,
      done: (to) => {
        setEditing(null);
        if (to === words.trim()) return;
        const keep = latest.current.hand!.keep;
        if (moved.thing === "note")
          return keep([
            to
              ? { kind: "note_text", id: moved.id, from: words, to }
              : { kind: "remove_note", id: moved.id, from: words },
          ]);
        if (section) {
          if (to)
            keep([{ kind: "section_title", id: moved.id, from: words, to }]);
          // A section that holds screens keeps a title.
          else if (!section.screens.length)
            keep([{ kind: "remove_section", id: moved.id, from: words }]);
          return;
        }
        // A flow gave this title: it becomes a section of the list.
        const { edits, titled } = pinned();
        const id = titled.get(moved.id);
        if (id && to)
          keep([...edits, { kind: "section_title", id, from: words, to }]);
      },
    });
  };

  const add = (kind: Kind, at: Point) => {
    const { design, page } = latest.current;
    const taken = kind === "note" ? design.notes : design.sections;
    const id = freeId(taken, `${kind}-${crypto.randomUUID().slice(0, 8)}`);
    const where = { id, page: pageName(design, page), position: within(at) };
    const made = (words: string): DesignEdit =>
      kind === "note"
        ? { kind: "add_note", text: words, ...where }
        : { kind: "add_section", title: words, ...where };
    const { edits } = pinned();
    latest.current.hand!.propose([...edits, made("")]);
    setEditing({
      node: `${kind === "note" ? "note" : "title"}:${id}`,
      words: "",
      done: (words) => {
        setEditing(null);
        latest.current.hand!.propose(null);
        if (words) latest.current.hand!.keep([...edits, made(words)]);
      },
    });
  };

  const pointOn = (surface: Element, x: number, y: number) => {
    const box = surface.getBoundingClientRect();
    const view = latest.current.camera.viewNow()!;
    return {
      x: (x - box.left - view.x) / view.z,
      y: (y - box.top - view.y) / view.z,
    };
  };
  const middle = () => {
    const box = latest.current.root!.querySelector(".design-canvas")!;
    const { left, top, width, height } = box.getBoundingClientRect();
    return pointOn(box, left + width / 2, top + height / 2);
  };

  const doubleClick = (event: MouseEvent<HTMLElement>) => {
    if (!editable) return;
    const target = event.target as Element;
    if (target.closest("[data-float], [contenteditable], .design-comment"))
      return;
    const free = target
      .closest(".design-section-title, .design-note")
      ?.closest<HTMLElement>(".react-flow__node");
    if (free?.dataset.id) return edit(movedOf(free.dataset.id));
    if (target.closest("[data-screen]") || wasHere.current) return;
    add("note", pointOn(event.currentTarget, event.clientX, event.clientY));
  };

  const contextMenu = (event: MouseEvent<HTMLElement>) => {
    const target = event.target as Element;
    if (!editable || target.closest("[data-screen], [data-float], textarea"))
      return;
    event.preventDefault();
    event.stopPropagation();
    setMenu({
      x: event.clientX,
      y: event.clientY,
      at: pointOn(event.currentTarget, event.clientX, event.clientY),
    });
  };

  const say = (moved: Moved, at: Point) =>
    setAnnounced(`${title(moved)} at ${at.x} across, ${at.y} down`);
  /** Starts a move by keyboard: the arrows move, Enter keeps, Escape puts back. */
  const startMove = (node: string) => {
    const moved = movedOf(node);
    const item = standing(moved);
    if (!editable || !item) return;
    const from = { x: item.x, y: item.y };
    keyed.current = { ...moved, from, at: from };
    nodeElement(latest.current.root, node)?.setAttribute("data-dragging", "");
    setAnnounced(
      `Moving ${title(moved)}. Arrows move, Shift moves further, Enter keeps, Escape puts it back.`,
    );
    // The menu that asked gives the focus back to its button first.
    setTimeout(() => latest.current.root?.focus({ preventScroll: true }));
  };
  const endMove = (kept: boolean) => {
    const move = keyed.current;
    if (!move) return;
    keyed.current = null;
    const element = nodeElement(latest.current.root, move.node);
    element?.removeAttribute("data-dragging");
    if (kept && keepMove(move, move.from, move.at)) return say(move, move.at);
    put(element, move.from);
    setAnnounced(`${title(move)} is back where it was.`);
  };

  const arrows: Record<string, [number, number]> = {
    ArrowLeft: [-1, 0],
    ArrowRight: [1, 0],
    ArrowUp: [0, -1],
    ArrowDown: [0, 1],
  };
  /** Comes before every other key of the viewer. */
  const onKey = (event: KeyboardEvent) => {
    const target = event.target as Element;
    // A slider has nothing of its own to undo.
    if (
      target.closest(
        "input:not([type=range]), textarea, [role=menu], [contenteditable]",
      )
    )
      return;
    const taken = () => {
      event.preventDefault();
      event.stopPropagation();
    };
    const letter = event.key.toLowerCase();
    if (
      (event.metaKey || event.ctrlKey) &&
      (letter === "z" || letter === "y")
    ) {
      // A page of one screen takes words and values, though nothing is arranged.
      const { hand } = latest.current;
      if (!hand?.writable) return;
      taken();
      endMove(false);
      return letter === "y" || event.shiftKey ? hand.redo() : hand.undo();
    }
    if (!editable || target.closest("input")) return;
    const arrow = arrows[event.key];
    const node = target
      .closest(".design-section-title, .design-note")
      ?.closest<HTMLElement>(".react-flow__node")?.dataset.id;
    if (arrow && !event.metaKey && !event.ctrlKey && !event.altKey) {
      if (!keyed.current && node) startMove(node);
      const move = keyed.current;
      if (!move) return;
      taken();
      const by = event.shiftKey ? STRIDE : STEP;
      move.at = within({
        x: move.at.x + arrow[0] * by,
        y: move.at.y + arrow[1] * by,
      });
      put(nodeElement(latest.current.root, move.node), move.at);
      return say(move, move.at);
    }
    if (keyed.current) {
      if (event.key !== "Enter" && event.key !== "Escape") return;
      taken();
      return endMove(event.key === "Enter");
    }
    if (!node) return;
    const moved = movedOf(node);
    if (event.key === "Enter") {
      taken();
      edit(moved);
    } else if (event.key === "Delete" || event.key === "Backspace") {
      const { design } = latest.current;
      const note = design.notes.find((each) => each.id === moved.id);
      const section = design.sections.find((each) => each.id === moved.id);
      if (moved.thing === "note" && note)
        latest.current.hand!.keep([
          { kind: "remove_note", id: moved.id, from: note.text },
        ]);
      else if (section && !section.screens.length)
        latest.current.hand!.keep([
          { kind: "remove_section", id: moved.id, from: section.title },
        ]);
      else return;
      taken();
      latest.current.root?.focus({ preventScroll: true });
    }
  };

  return {
    editable,
    announced,
    onKey,
    move: editable ? startMove : undefined,
    surface: {
      editing,
      editable,
      press,
      doubleClick,
      contextMenu,
      /** For the zoom menu, where the keyboard reaches it. */
      addInView: (kind: Kind) => add(kind, middle()),
    },
    menu: menu && (
      <DropdownMenu open onOpenChange={(open) => !open && setMenu(null)}>
        <DropdownMenuTrigger asChild>
          <span
            aria-hidden="true"
            className="design-menu-at"
            style={{ left: menu.x, top: menu.y }}
          />
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start">
          {ADDED.map(({ label, kind }) => (
            <DropdownMenuItem key={kind} onSelect={() => add(kind, menu.at)}>
              {label}
            </DropdownMenuItem>
          ))}
          <DropdownMenuItem
            onSelect={() => (camera.here ? camera.allScreens() : camera.fit())}
          >
            All screens
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    ),
  };
}

export type HandSurface = ReturnType<typeof useHandCanvas>["surface"];
