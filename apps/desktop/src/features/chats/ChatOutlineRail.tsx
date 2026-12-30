import { memo, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import type { OutlineAgent, OutlineTurn } from "./chat-transcript-tools";
import "./chat-transcript-tools.css";

export const ChatOutlineRail = memo(function ChatOutlineRail({
  turns,
  narrow,
  current,
  onTurn,
  onAgent,
}: {
  turns: readonly OutlineTurn[];
  narrow: boolean;
  current: string | undefined;
  onTurn: (turn: OutlineTurn) => void;
  onAgent: (agent: OutlineAgent) => void;
}) {
  if (narrow || turns.length < 2) return null;
  return (
    <Outline
      ticks={turns}
      current={current}
      onTurn={onTurn}
      onAgent={onAgent}
    />
  );
});

/** The list opens with the turn in view in its middle. */
const centreCurrent = (list: HTMLUListElement | null) => {
  const item = list?.querySelector("[aria-current]");
  if (!list || !item) return;
  const box = list.getBoundingClientRect();
  const row = item.getBoundingClientRect();
  list.scrollTop += row.top - box.top - (box.height - row.height) / 2;
};

function Outline({
  ticks,
  current,
  onTurn,
  onAgent,
}: {
  ticks: readonly OutlineTurn[];
  current: string | undefined;
  onTurn: (turn: OutlineTurn) => void;
  onAgent: (agent: OutlineAgent) => void;
}) {
  const [mode, setMode] = useState<"hover" | "open" | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const chosen = useRef(false);
  const popover = useRef<HTMLDivElement>(null);
  const clearHover = () => clearTimeout(timer.current);
  const leave = () => {
    clearHover();
    timer.current = setTimeout(
      () => setMode((last) => (last === "hover" ? null : last)),
      120,
    );
  };
  useEffect(() => clearHover, []);
  const choose = (action: () => void) => {
    chosen.current = true;
    setMode(null);
    action();
  };
  return (
    <nav className="chat-outline-rail" aria-label="Turn Outline">
      <Popover
        open={mode !== null}
        onOpenChange={(open) => setMode(open ? "open" : null)}
      >
        <PopoverTrigger asChild>
          <button
            type="button"
            aria-label={`Turn Outline, ${ticks.length} turns`}
            className="chat-outline-trigger flex max-h-48 w-7 flex-col items-end gap-1 overflow-y-auto rounded-md px-1.5 py-2 hover:bg-accent focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
            onPointerEnter={(event) => {
              if (event.pointerType === "touch") return;
              clearHover();
              setMode((last) => last ?? "hover");
            }}
            onPointerLeave={leave}
            onClick={(event) => {
              if (mode !== "hover") return;
              event.preventDefault();
              setMode("open");
              popover.current?.querySelector("button")?.focus();
            }}
            onKeyDown={(event) => {
              if (event.key === "Escape" && mode === "hover") {
                event.preventDefault();
                setMode(null);
              }
            }}
          >
            {ticks.map((turn) => (
              <span
                key={turn.id}
                aria-hidden="true"
                className="flex flex-col items-end gap-1"
              >
                <span
                  className="chat-outline-tick"
                  data-current={turn.id === current ? "" : undefined}
                />
                {turn.agents.map((agent) => (
                  <span
                    key={agent.anchor}
                    className="chat-outline-tick"
                    data-sub=""
                  />
                ))}
              </span>
            ))}
          </button>
        </PopoverTrigger>
        <PopoverContent
          ref={popover}
          side="left"
          align="start"
          aria-label="Turn Outline"
          className="w-90"
          onPointerEnter={clearHover}
          onPointerLeave={leave}
          onOpenAutoFocus={(event) => {
            if (mode === "hover") event.preventDefault();
          }}
          onCloseAutoFocus={(event) => {
            if (chosen.current) event.preventDefault();
            chosen.current = false;
          }}
        >
          <div className="chat-outline-title">Turn Outline</div>
          <ul ref={centreCurrent} className="chat-outline-list">
            {ticks.map((turn) => (
              <li key={turn.id}>
                <Button
                  variant="ghost"
                  size="sm"
                  className="w-full justify-start"
                  aria-current={turn.id === current ? "location" : undefined}
                  onClick={() => choose(() => onTurn(turn))}
                >
                  <span className="truncate">{turn.label}</span>
                </Button>
                {turn.agents.map((agent) => (
                  <div key={agent.anchor} className="pl-4">
                    <Button
                      variant="ghost"
                      size="sm"
                      className="w-full justify-start"
                      onClick={() => choose(() => onAgent(agent))}
                    >
                      <span className="truncate">{agent.label}</span>
                    </Button>
                  </div>
                ))}
              </li>
            ))}
          </ul>
        </PopoverContent>
      </Popover>
    </nav>
  );
}
