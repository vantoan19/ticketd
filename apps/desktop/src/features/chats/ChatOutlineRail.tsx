import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import type { OutlineAgent, OutlineTurn } from "./chat-transcript-tools";

export function ChatOutlineRail({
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
}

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
    <nav className="absolute end-4 top-4" aria-label="Turn Outline">
      <Popover
        open={mode !== null}
        onOpenChange={(open) => setMode(open ? "open" : null)}
      >
        <PopoverTrigger asChild>
          <button
            type="button"
            aria-label={`Turn Outline, ${ticks.length} turns`}
            className="flex max-h-48 w-7 flex-col items-end gap-1 overflow-hidden rounded-md px-1.5 py-2 hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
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
                  className={
                    turn.id === current
                      ? "h-0.5 w-4 rounded-full bg-foreground"
                      : "h-0.5 w-4 rounded-full bg-muted-foreground"
                  }
                />
                {turn.agents.map((agent) => (
                  <span
                    key={agent.anchor}
                    className="h-0.5 w-2 rounded-full bg-muted-foreground"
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
          className="w-64"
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
          <div className="px-2 py-1 text-xs font-medium text-muted-foreground">
            Turn Outline
          </div>
          <ul className="m-0 flex max-h-64 list-none flex-col overflow-auto p-0">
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
