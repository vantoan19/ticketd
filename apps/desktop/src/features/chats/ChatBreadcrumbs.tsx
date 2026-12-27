import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Bot, ChevronDown } from "@/lib/icons";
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

const TICKET_CRUMB_FALLBACK_WIDTH = 176;
const CRUMB_GAP = 4;

export function ChatBreadcrumbs({
  crumb,
  chatTitle,
  ancestors,
  agent,
  onSelect,
}: {
  crumb?: ReactNode;
  chatTitle: string;
  ancestors: readonly SubAgent[];
  agent: SubAgent;
  onSelect: (id: string | null) => void;
}) {
  const nav = useRef<HTMLElement>(null);
  const [width, setWidth] = useState(0);
  const [crumbWidth, setCrumbWidth] = useState(0);
  const hasCrumb = Boolean(crumb);
  useLayoutEffect(() => {
    const element = nav.current;
    if (!element) return;
    const measureCrumb = (node: Element | null) => {
      if (!(node instanceof HTMLElement)) return 0;
      return Math.max(node.offsetWidth, node.getBoundingClientRect().width);
    };
    setWidth(element.clientWidth);
    setCrumbWidth(hasCrumb ? measureCrumb(element.firstElementChild) : 0);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        if (entry.target === element && entry.contentRect.width > 0) {
          setWidth(entry.contentRect.width);
        } else if (
          hasCrumb &&
          entry.target === element.firstElementChild &&
          entry.contentRect.width > 0
        ) {
          setCrumbWidth(
            entry.target instanceof HTMLElement
              ? Math.max(entry.target.offsetWidth, entry.contentRect.width)
              : entry.contentRect.width,
          );
        }
      }
    });
    observer.observe(element);
    if (hasCrumb && element.firstElementChild) {
      observer.observe(element.firstElementChild);
    }
    return () => observer.disconnect();
  }, [hasCrumb]);
  // Reserve any leading Ticket crumb's width alongside Main Chat and the current
  // title, leaving enough of each ancestor's label to recognize it.
  const reserved = hasCrumb
    ? crumbWidth > 0
      ? crumbWidth + CRUMB_GAP
      : TICKET_CRUMB_FALLBACK_WIDTH
    : 0;
  const available = Math.max(0, width - reserved);
  const overflow =
    ancestors.length > 0 &&
    width > 0 &&
    available < 180 + ancestors.length * 86;
  const collapseMain = overflow && available < 224;
  return (
    <nav
      ref={nav}
      className="chat-crumb-path"
      data-compact-path={collapseMain ? "" : undefined}
      aria-label="Conversation path"
    >
      {crumb}
      {!collapseMain && (
        <ReturnCrumb
          origin={chatTitle}
          arrow={!crumb}
          onReturn={() => onSelect(null)}
        />
      )}
      {overflow ? (
        <>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                variant="ghost"
                size="compact"
                data-crumb-overflow=""
                aria-label={`Show ${ancestors.length} ${ancestors.length === 1 ? "ancestor" : "ancestors"}`}
              >
                <span>…{!collapseMain && ` (${ancestors.length})`}</span>
                {!collapseMain && <ChevronDown aria-hidden />}
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start">
              {collapseMain && (
                <DropdownMenuItem onSelect={() => onSelect(null)}>
                  {chatTitle}
                </DropdownMenuItem>
              )}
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
      <span className="chat-subagent-kind">Sub-agent</span>
    </nav>
  );
}
