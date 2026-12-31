/** The line in a Chat while its agent waits for one of the two browsers. */
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/ui/button";
import { useNow } from "@/features/chats/use-now";
import type { AgentBrowser } from "@/lib/api/agent-browsers";
import { Clock } from "@/lib/icons";
import {
  AgentBrowserClientContext,
  loadAgentBrowserClient,
  useAgentBrowsers,
} from "./store";

const WAITING = "Waiting for a free browser · Two are in use";

export function BrowserWaitLines({ chatId }: { chatId: string }) {
  return useAgentBrowsers()
    .filter((one) => one.chat === chatId && one.stage === "queued")
    .map((one) => <WaitLine key={one.id} browser={one} />);
}

function WaitLine({ browser }: { browser: AgentBrowser }) {
  const client = useContext(AgentBrowserClientContext);
  const [cancelled, setCancelled] = useState(false);
  // Filled after the line is there, so that a screen reader hears it arrive.
  const [spoken, setSpoken] = useState("");
  useEffect(() => {
    const later = setTimeout(() => setSpoken(WAITING));
    return () => clearTimeout(later);
  }, []);
  const now = useNow(browser.closes_at !== null);
  const left =
    browser.closes_at === null
      ? null
      : Math.max(0, Math.ceil((browser.closes_at - now) / 1000));

  // The line goes with its Cancel: the focus stays in the Chat.
  const group = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const line = group.current!;
    return () => {
      if (line.contains(document.activeElement))
        line
          .closest<HTMLElement>(".chat-scroll")
          ?.focus({ preventScroll: true });
    };
  }, []);

  async function cancel() {
    if (cancelled) return;
    setCancelled(true);
    try {
      await (await loadAgentBrowserClient(client)).control(browser.id, "stop");
    } catch {
      // It still waits, so it can be asked again.
      setCancelled(false);
    }
  }

  return (
    <div ref={group} className="chat-records-group mb-3">
      <div className="chat-records">
        <Clock size={16} aria-hidden="true" />
        <span className="chat-records-items" aria-hidden="true">
          {WAITING}
          {left !== null && ` · gives up in ${left} s`}
        </span>
        <span className="sr-only" role="status">
          {spoken}
        </span>
        <Button
          type="button"
          variant="link"
          size="inline"
          busy={cancelled}
          onClick={() => void cancel()}
        >
          {cancelled ? "Cancelling…" : "Cancel"}
        </Button>
      </div>
    </div>
  );
}
