import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Bot, ChevronDown } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ReturnCrumb } from "@/components/ui/list-header";
import { Tooltip } from "@/components/ui/tooltip";
import type { SubAgent } from "@/features/chats/client";

export function ChatBreadcrumbs({
  crumb,
  ancestors,
  agent,
  onSelect,
}: {
  crumb?: ReactNode;
  ancestors: readonly SubAgent[];
  agent: SubAgent;
  onSelect: (id: string | null) => void;
}) {
  const nav = useRef<HTMLElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const element = nav.current;
    if (!element) return;
    setWidth(element.clientWidth);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry && entry.contentRect.width > 0)
        setWidth(entry.contentRect.width);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  // Leave room for Main Chat and the current title, with enough of each
  // ancestor's label to recognize it. The menu keeps the full names.
  const overflow =
    ancestors.length > 0 && width > 0 && width < 180 + ancestors.length * 86;
  return (
    <nav ref={nav} className="chat-crumb-path" aria-label="Conversation path">
      {crumb}
      <ReturnCrumb
        origin="Main Chat"
        arrow={!crumb}
        onReturn={() => onSelect(null)}
      />
      {overflow ? (
        <>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                variant="ghost"
                size="compact"
                aria-label={`Show ${ancestors.length} ${ancestors.length === 1 ? "ancestor" : "ancestors"}`}
              >
                <span>… ({ancestors.length})</span>
                <ChevronDown aria-hidden />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start">
              <DropdownMenuItem onSelect={() => onSelect(null)}>
                Main Chat
              </DropdownMenuItem>
              {ancestors.map((each) => (
                <DropdownMenuItem
                  key={each.id}
                  onSelect={() => onSelect(each.id)}
                >
                  {each.title}
                </DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>
          <span className="chat-crumb-separator" aria-hidden>
            /
          </span>
        </>
      ) : (
        ancestors.map((each) => (
          <ReturnCrumb
            key={each.id}
            origin={each.title}
            arrow={false}
            onReturn={() => onSelect(each.id)}
          />
        ))
      )}
      <Bot size={16} className="chat-subagent-mark" aria-hidden />
      <Tooltip content={agent.title} overflowOnly>
        <h2
          id="chat-heading"
          className="chat-head-title"
          tabIndex={-1}
          aria-current="page"
        >
          {agent.title}
        </h2>
      </Tooltip>
    </nav>
  );
}
