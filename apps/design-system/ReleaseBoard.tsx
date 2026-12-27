import { useId, useLayoutEffect, useRef, useState } from "react";
import { m } from "motion/react";
import { Card } from "@/components/ui/card";
import { glide } from "@/components/ui/row-motion";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { ContentFrame, type ContentState } from "./ContentFrame";

import "@/features/tickets/ticket-board.css";

const columns = ["Todo", "In progress", "Done"] as const;
type Lane = (typeof columns)[number];
type Order = Record<Lane, string[]>;
const initialOrder: Order = {
  Todo: ["Review notes", "Check keyboard focus", "Test narrow windows"],
  "In progress": ["Verify release build"],
  Done: ["Prepare checklist"],
};

function move(order: Order, name: string, target: Lane, index: number): Order {
  const source = columns.find((column) => order[column].includes(name))!;
  const next = {
    ...order,
    [source]: order[source].filter((item) => item !== name),
  };
  const rows = next[target].slice();
  rows.splice(Math.max(0, index), 0, name);
  next[target] = rows;
  return next;
}

export function ReleaseBoard({ initial }: ContentState) {
  const [order, setOrder] = useState(initialOrder);
  const [lifted, setLifted] = useState<{
    name: string;
    before: Order;
    pointer: boolean;
  } | null>(null);
  const [message, announce] = useState("");
  const focus = useRef<string | null>(null);
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const help = useId();

  useLayoutEffect(() => {
    if (focus.current) buttons.current.get(focus.current)?.focus();
    focus.current = null;
  }, [lifted, order]);

  function finish(next: Order | null) {
    if (!lifted) return;
    setOrder(next ?? lifted.before);
    focus.current = lifted.name;
    announce(
      next
        ? `Placed ${lifted.name} in ${columns.find((column) => next[column].includes(lifted.name))}.`
        : "Move canceled.",
    );
    setLifted(null);
  }
  function lift(name: string, pointer = false) {
    setLifted({ name, before: order, pointer });
    announce(`Moving ${name}.`);
  }

  return (
    <ContentFrame key={initial} initial={initial} title="Release board">
      <p id={help} className="px-4 py-2 text-sm">
        Drag a card, or press Space to pick it up. Move with the arrow keys,
        then press Space to drop or Escape to cancel.
      </p>
      <div role="status" className="sr-only">
        {message}
      </div>
      <div className="q-scroll ticket-board">
        {columns.map((column, lane) => (
          <section key={column} className="board-column">
            <div className="board-column-header">
              <h2 className="flex items-center gap-2 font-medium">
                <StatusIcon decorative status={column} />
                {column}
              </h2>
            </div>
            <ol
              className="q-scroll board-column-body"
              aria-label={column}
              onDragOver={(event) => {
                if (lifted?.pointer) event.preventDefault();
              }}
              onDrop={(event) => {
                if (!lifted?.pointer) return;
                event.preventDefault();
                const items = Array.from(event.currentTarget.children);
                const at = items.findIndex((item) => {
                  const rect = item.getBoundingClientRect();
                  return event.clientY < rect.top + rect.height / 2;
                });
                const before = items
                  .slice(0, at < 0 ? items.length : at)
                  .filter(
                    (item) => item.getAttribute("data-card") !== lifted.name,
                  );
                finish(move(order, lifted.name, column, before.length));
              }}
            >
              {order[column].map((name, index) => (
                <m.li
                  key={name}
                  data-card={name}
                  {...glide(order[column].join())}
                >
                  <Card variant="board" asChild>
                    <button
                      type="button"
                      draggable
                      aria-describedby={help}
                      aria-pressed={lifted?.name === name}
                      ref={(node) => {
                        if (node) buttons.current.set(name, node);
                        else buttons.current.delete(name);
                      }}
                      className="w-full cursor-grab p-3 text-start aria-pressed:ring-2 aria-pressed:ring-ring"
                      onDragStart={(event) => {
                        event.dataTransfer.setData("text/plain", name);
                        lift(name, true);
                      }}
                      onDragEnd={() => {
                        if (lifted?.pointer) finish(null);
                      }}
                      onBlur={(event) => {
                        if (
                          event.relatedTarget &&
                          lifted?.name === name &&
                          !lifted.pointer
                        ) {
                          setOrder(lifted.before);
                          setLifted(null);
                          announce("Move canceled.");
                        }
                      }}
                      onClick={() => {
                        if (!lifted) lift(name);
                        else if (lifted.name === name) finish(order);
                      }}
                      onKeyDown={(event) => {
                        if (lifted?.name !== name) return;
                        if (event.key === "Escape") {
                          event.preventDefault();
                          finish(null);
                          return;
                        }
                        if (!event.key.startsWith("Arrow") || lifted.pointer)
                          return;
                        event.preventDefault();
                        const side =
                          event.key === "ArrowRight"
                            ? 1
                            : event.key === "ArrowLeft"
                              ? -1
                              : 0;
                        const target = columns[lane + side];
                        if (!target) return;
                        const at = side
                          ? order[target].length
                          : Math.max(
                              0,
                              Math.min(
                                order[column].length - 1,
                                index + (event.key === "ArrowUp" ? -1 : 1),
                              ),
                            );
                        focus.current = name;
                        setOrder(move(order, name, target, at));
                        announce(`${name}, ${target}, position ${at + 1}.`);
                      }}
                    >
                      {name}
                    </button>
                  </Card>
                </m.li>
              ))}
            </ol>
          </section>
        ))}
      </div>
    </ContentFrame>
  );
}
