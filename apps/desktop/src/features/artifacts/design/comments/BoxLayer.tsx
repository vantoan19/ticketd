/** The open box and the outline of its part, on the canvas in canvas units. */
import { memo, useContext, useEffect, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { useBackLayer } from "@/lib/back-layers";
import { designWaiting } from "@/lib/api/design-waiting";
import type { PlacedScreen } from "../canvas/arrange";
import { CommentBox } from "./CommentBox";
import { CommentsContext, type CanvasComments, type OpenBox } from "./context";
import { PartOutline } from "./PartOutline";
import { boxOf, resizable } from "./part";
import { useDraft } from "./use-draft";
import { toSend } from "./use-send";

/** Narrower than this, the box is a sheet above the field. */
const SMALL = "(max-width: 640px)";

function useSmallWindow() {
  return useSyncExternalStore(
    (changed) => {
      const query = window.matchMedia?.(SMALL);
      query?.addEventListener("change", changed);
      return () => query?.removeEventListener("change", changed);
    },
    () => window.matchMedia?.(SMALL).matches ?? false,
  );
}

function Box({
  comments,
  open,
  screen,
}: {
  comments: CanvasComments;
  open: OpenBox;
  screen: PlacedScreen;
}) {
  const draft = useDraft(open.start, comments.reload);
  const small = useSmallWindow();
  const { close, send } = comments;
  useBackLayer(true, close);
  // A press anywhere else on the canvas closes the box; its words wait.
  useEffect(() => {
    const press = (event: PointerEvent) => {
      const target = event.target as Element;
      if (
        target.closest("[data-box-part], [data-radix-popper-content-wrapper]")
      )
        return;
      if (target.closest(".design-viewer")) close();
    };
    document.addEventListener("pointerdown", press, true);
    return () => document.removeEventListener("pointerdown", press, true);
  }, [close]);

  const { place, destination, side } = open;
  const part = boxOf(place, destination);
  const held = comments.waiting.find(
    (each) => each.discussion_id === open.start.discussion_id,
  );
  // Beside the part the edges line up; under or over it the box leaves it free.
  const low = side.x === "under" ? side.y === "down" : side.y === "up";
  const at = {
    x: screen.x + part.x + (side.x === "left" ? 0 : part.width),
    y: screen.y + part.y + (low ? part.height : 0),
  };

  const add = async () => {
    const id = await draft.flush();
    if (!id) return;
    if (draft.note) {
      await designWaiting.note(id);
      comments.reload();
    }
    await draft.close();
    close();
  };
  const sendNow = async () => {
    if (!(await draft.flush())) return;
    if (await comments.sendAll()) {
      await draft.close();
      close();
    }
  };
  const bin = async () => {
    const id = await draft.close();
    close();
    if (id) await comments.remove(id);
  };

  const box = (
    <CommentBox
      inSheet={small && !!comments.sheet}
      name={place.words || place.title}
      why={open.why}
      draft={draft}
      at={at}
      side={side}
      send={send}
      waiting={
        toSend(comments.waiting).filter(
          (each) => each.discussion_id !== draft.id,
        ).length
      }
      sending={held?.sending ?? null}
      gone={held?.gone ?? false}
      onAdd={() => void add()}
      onSend={() => void sendNow()}
      onDelete={() => void bin()}
      onClose={close}
    />
  );
  return (
    <>
      <div
        className="design-outline-at"
        style={{ left: screen.x, top: screen.y }}
      >
        <PartOutline
          part={part}
          wish={draft.wish}
          screen={destination.screen}
          onWish={resizable(place) && !held?.sending ? draft.resize : undefined}
        />
      </div>
      {small && comments.sheet ? createPortal(box, comments.sheet) : box}
    </>
  );
}

export const BoxLayer = memo(function BoxLayer({
  screens,
}: {
  screens: PlacedScreen[];
}) {
  const comments = useContext(CommentsContext);
  const open = comments?.open;
  const screen = open && screens.find(({ id }) => id === open.destination.id);
  if (!comments || !open || !screen) return null;
  return <Box key={open.key} comments={comments} open={open} screen={screen} />;
});
