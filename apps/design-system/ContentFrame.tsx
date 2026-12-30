import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { SearchX } from "lucide-react";
import { PaneHeader } from "@/components/ui/list-header";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { EmptyState } from "@/components/ui/empty-state";
import { Skeleton } from "@/components/ui/skeleton";
import { emptyCopy } from "@/lib/empty-copy-views";

import type { ContentState } from "./content-states";
export type { ContentState } from "./content-states";
export function ContentFrame({
  initial,
  title,
  children,
  canvas = false,
}: ContentState & { title: string; children: ReactNode; canvas?: boolean }) {
  const [state, setState] = useState(initial);
  const refresh = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);
  const busy = state === "refreshing";
  const visible = state === "ready" || busy;
  function recover() {
    restore.current = true;
    setState("ready");
  }
  useLayoutEffect(() => {
    if (restore.current) {
      restore.current = false;
      refresh.current?.focus();
    }
  }, [state]);
  const copy = emptyCopy("board-column-filtered");
  return (
    <section
      aria-label={title}
      className="flex h-144 catalog-viewport min-h-72 flex-col overflow-hidden"
    >
      <PaneHeader
        title={title}
        actions={
          visible ? (
            <Button
              ref={refresh}
              variant="outline"
              size="sm"
              onClick={() => setState(busy ? "ready" : "refreshing")}
            >
              {busy ? "Finish refresh" : "Refresh"}
            </Button>
          ) : undefined
        }
      />
      {visible && (
        <div className="px-4 py-1 text-sm text-muted-foreground" role="status">
          {busy ? "Refreshing…" : "Up to date"}
        </div>
      )}
      {state === "loading" && (
        <div role="status" className="mx-auto grid w-full max-w-xl gap-4 p-6">
          Loading…
          <Skeleton className="h-6 w-1/2" />
          <Skeleton className="h-4 w-full" />
          <Skeleton className="h-4 w-3/4" />
          <Button
            size="sm"
            variant="outline"
            className="justify-self-start"
            onClick={recover}
          >
            Finish loading
          </Button>
        </div>
      )}
      {state === "empty" && (
        <EmptyState
          anchor={canvas ? "center" : "top"}
          role="status"
          icon={<SearchX />}
          title={copy.title}
          description="Clear the filters to see all the available content."
          action={
            <Button size="sm" variant="outline" onClick={recover}>
              Clear filters
            </Button>
          }
        />
      )}
      {state === "unavailable" && (
        <div className="mx-auto w-full max-w-xl p-6">
          <FailureAlert
            failure={{
              code: "unavailable",
              title: "Couldn’t load this view",
              sentence: "The workspace was temporarily unavailable.",
              action: "retry",
              details: "",
            }}
            onRetry={recover}
          />
        </div>
      )}
      {visible && children}
    </section>
  );
}
