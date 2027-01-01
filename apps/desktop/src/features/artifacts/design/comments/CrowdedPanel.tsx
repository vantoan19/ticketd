/** The comments behind one pin, each one step away. */
import { useContext, useEffect, useRef } from "react";
import { useBackLayer } from "@/lib/back-layers";
import { CanvasPanel } from "../canvas/floats";
import { CommentsContext } from "./context";
import type { PinItem } from "./pins";

function List({
  items,
  name,
  onOpen,
  onClose,
}: {
  items: PinItem[];
  /** The one part they are all about, if they are about one. */
  name: string | null;
  onOpen: (id: string) => void;
  onClose: () => void;
}) {
  useBackLayer(true, onClose);
  const first = useRef<HTMLButtonElement>(null);
  useEffect(() => first.current?.focus({ preventScroll: true }), []);
  return (
    <CanvasPanel
      title={`${items.length} comments ${name ? `on ${name}` : "here"}`}
      onClose={onClose}
    >
      <ol className="design-crowd">
        {items.map((item, at) => (
          <li key={item.id}>
            <button
              ref={at ? undefined : first}
              type="button"
              onClick={() => onOpen(item.id)}
            >
              <b>{item.number}</b>
              {item.words}
            </button>
          </li>
        ))}
      </ol>
    </CanvasPanel>
  );
}

export function CrowdedPanel() {
  const comments = useContext(CommentsContext);
  if (!comments?.listing) return null;
  return (
    <List
      {...comments.listing}
      onOpen={comments.openPin}
      onClose={comments.unlist}
    />
  );
}
