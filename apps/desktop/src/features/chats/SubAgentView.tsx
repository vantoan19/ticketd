import {
  useCallback,
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
} from "react";
import {
  Bot,
  Check,
  ChevronDown,
  ChevronRight,
  Info,
  Square,
  Unplug,
  X,
} from "@/lib/icons";
import { CopyButton } from "@/components/ui/copy-button";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { useChatClient } from "@/features/chats/client";
import { TranscriptMarkdown } from "@/features/chats/ChatMarkdown";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { SubAgentTray } from "@/features/chats/SubAgentTray";
import { InSubAgent } from "@/features/chats/sub-agent-context";
import { syncSubAgentLinkWorkspaceGeneration } from "@/features/chats/sub-agent-link-writes";
import { endingWords } from "@/features/chats/sub-agent-words";
import type { SubAgentViewData } from "@/features/chats/sub-agents";
import { useChatRequests } from "@/features/chats/use-chats";
import { ChatSearchContext } from "@/features/chats/use-chat-search";
import {
  JumpToLatest,
  Transcript,
  type TranscriptActions,
} from "@/features/chats/Transcript";
import {
  ReadingContext,
  useTranscriptScroll,
} from "@/features/chats/use-transcript-scroll";

/** The brief the main agent or parent sub-agent gave this sub-agent. */
function Brief({ view }: { view: SubAgentViewData }) {
  const { brief, chat } = view;
  const text = useRef<HTMLQuoteElement>(null);
  const [open, setOpen] = useState(false);
  // Four lines, then Show more; only a brief that is cut has the control.
  const [cut, setCut] = useState(false);
  // Measured again when the pane changes width: a brief that fit can be cut.
  useLayoutEffect(() => {
    const box = text.current;
    if (!box || open) return;
    const measure = () => setCut(box.scrollHeight > box.clientHeight + 1);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(box);
    return () => observer.disconnect();
  }, [brief.text, open]);
  return (
    <div className="chat-part" data-kind="brief" data-anchor="">
      <figure className="chat-brief chat-subagent-brief">
        <figcaption className="chat-brief-source">
          {brief.fromSubAgent ? (
            <Bot size={14} aria-hidden />
          ) : (
            <HarnessMark
              harness={chat.harness.id}
              {...(chat.harness.mark_id && { markId: chat.harness.mark_id })}
              name={chat.harness.name}
              decorative
            />
          )}
          <span>{brief.source}</span>
        </figcaption>
        {brief.text && (
          <blockquote
            ref={text}
            className="chat-brief-text"
            data-open={open ? "" : undefined}
            data-unreported={brief.reported ? undefined : ""}
          >
            {brief.text}
          </blockquote>
        )}
        {(cut || open) && (
          <button
            type="button"
            className="chat-brief-more"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {open ? "Show less" : "Show more"}
          </button>
        )}
      </figure>
    </div>
  );
}

/**
 * A sub-agent's white-paper page, in the Chat's pane: its attributed request,
 * compact notes, folded steps with Result or Failure card when ended, and
 * pinned status foot.
 */
export function SubAgentView({
  view,
  actions,
  historyControl,
  historyStart,
  revealStep,
  tray,
}: {
  view: SubAgentViewData;
  actions: TranscriptActions;
  historyControl?: ReactNode;
  historyStart: number | null;
  revealStep?: { step: string } | undefined;
  tray: Omit<ComponentProps<typeof SubAgentTray>, "view" | "focusConversation">;
}) {
  const { chat, agent, endedSummary } = view;
  const client = useChatClient();
  const { workspaceGeneration = 0 } = useChatRequests();
  const search = useContext(ChatSearchContext);
  const [body, setBody] = useState<HTMLDivElement | null>(null);
  const [stepsOpen, setStepsOpen] = useState(false);
  const stepsBodyId = useId();
  const { root, content, marker, following, reading, follow, onScroll } =
    useTranscriptScroll(`${chat.id}/${agent.id}`, { historyStart });
  useLayoutEffect(() => {
    syncSubAgentLinkWorkspaceGeneration(client, workspaceGeneration);
  }, [client, workspaceGeneration]);
  const focusConversation = useCallback(
    () => root.current?.focus({ preventScroll: true }),
    [root],
  );
  const hasSearchMatch = Boolean(
    endedSummary &&
    search?.active &&
    search.active.anchor !== endedSummary.resultItemId &&
    search.active.anchor !== endedSummary.failureMarkerId &&
    view.items.some((item) => item.id === search.active?.anchor),
  );
  const showSteps = stepsOpen || hasSearchMatch || Boolean(revealStep);
  const ending =
    !endedSummary && view.ending
      ? endingWords(view.ending, chat.harness.name)
      : null;
  const trail =
    endedSummary?.kind === "result" ? (
      <section
        className="chat-subagent-card"
        aria-label="Result, sent to the main agent"
        data-anchor={endedSummary.resultItemId ?? ""}
      >
        <header className="chat-subagent-card-head">
          <span className="chat-subagent-card-title">
            <Check size={14} aria-hidden />
            <span>Result, sent to the main agent</span>
          </span>
          <CopyButton
            text={endedSummary.text}
            label="Copy result"
            size="icon-card"
          />
        </header>
        <div
          className="chat-subagent-card-body chat-ai"
          data-chat-search={endedSummary.resultItemId}
        >
          <TranscriptMarkdown source={endedSummary.text} />
        </div>
      </section>
    ) : endedSummary?.kind === "failed" ? (
      <section
        className="chat-subagent-card"
        data-tone="error"
        role="status"
        aria-label="Failed"
        data-anchor={endedSummary.failureMarkerId ?? ""}
      >
        <header className="chat-subagent-card-head">
          <span className="chat-subagent-card-title">
            <X size={14} aria-hidden />
            <span>Failed</span>
          </span>
        </header>
        {endedSummary.reason && (
          <p
            className="chat-subagent-card-body chat-subagent-card-error"
            data-chat-search={endedSummary.failureMarkerId}
          >
            {endedSummary.reason}
          </p>
        )}
      </section>
    ) : (
      ending && (
        <div className="chat-end" data-anchor="">
          <p className="chat-line chat-end-marker">
            <span className="chat-row-icon" aria-hidden="true">
              {ending.icon === "unplug" ? (
                <Unplug size={16} />
              ) : (
                <Square
                  size={12}
                  fill="currentColor"
                  className="chat-stop-mark"
                />
              )}
            </span>
            <span>{ending.text}</span>
          </p>
        </div>
      )
    );
  return (
    <OverlayBoundary element={body}>
      <div ref={setBody} className="chat-body chat-subagent-page">
        <div className="chat-reading">
          <ReadingContext value={reading}>
            <div
              ref={root}
              className="chat-scroll q-scroll"
              tabIndex={0}
              aria-label="Conversation"
              onScroll={onScroll}
            >
              <InSubAgent value>
                <Transcript
                  chat={chat}
                  items={view.items}
                  parts={
                    endedSummary
                      ? showSteps
                        ? endedSummary.foldedParts
                        : []
                      : view.parts
                  }
                  alwaysOpenTurns={Boolean(endedSummary)}
                  partsId={endedSummary && showSteps ? stepsBodyId : undefined}
                  actions={actions}
                  revealStep={revealStep}
                  readOnly
                  markerRef={marker}
                  contentRef={content}
                  lead={
                    <>
                      <Brief view={view} />
                      {historyControl}
                      {view.limits && (
                        <div className="chat-part" data-kind="note">
                          <p className="chat-line chat-note chat-subagent-note">
                            <Info size={16} aria-hidden />
                            <span>
                              {`${chat.harness.name} doesn't report a sub-agent's messages or when it finishes, and can't stop one alone. ticketd shows its steps and counts it as ended when the turn ends.`}
                            </span>
                          </p>
                        </div>
                      )}
                      {endedSummary?.hasFold && (
                        <div className="chat-part" data-kind="fold">
                          {endedSummary.foldedParts.length > 0 ? (
                            <button
                              type="button"
                              className="chat-fold chat-subagent-fold"
                              aria-expanded={showSteps}
                              aria-controls={
                                showSteps ? stepsBodyId : undefined
                              }
                              onClick={() => setStepsOpen((open) => !open)}
                            >
                              <span>{endedSummary.foldLabel}</span>
                              {showSteps ? (
                                <ChevronDown size={13} aria-hidden />
                              ) : (
                                <ChevronRight size={13} aria-hidden />
                              )}
                            </button>
                          ) : (
                            <p className="chat-line chat-subagent-fold-static">
                              {endedSummary.foldLabel}
                            </p>
                          )}
                        </div>
                      )}
                    </>
                  }
                  trail={trail}
                />
              </InSubAgent>
            </div>
          </ReadingContext>
          <JumpToLatest
            shown={!following}
            items={view.items}
            onJump={() => follow()}
          />
        </div>
        <footer
          className="chat-dock"
          role="region"
          aria-label="Sub-agent status and actions"
        >
          <SubAgentTray
            {...tray}
            view={view}
            focusConversation={focusConversation}
          />
        </footer>
      </div>
    </OverlayBoundary>
  );
}
