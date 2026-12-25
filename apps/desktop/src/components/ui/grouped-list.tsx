import type { ReactNode } from "react";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  type ShortcutId,
} from "@/lib/shortcuts";
import { EmptyState } from "@/components/ui/empty-state";
import { Pager } from "@/components/ui/pager";
import { FailureAlert } from "@/components/ui/failure-alert";
import { WaitingGate } from "@/components/ui/waiting";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { useWaitingDelay } from "@/lib/waiting";
import type { GroupedListItemProps } from "./use-grouped-list";
import "./grouped-list.css";

/** A fold button that sits in the same roving order as the rows it heads. */
export function GroupHeader({
  label,
  count,
  open,
  onOpenChange,
  roving,
  foldShortcut,
}: {
  label: ReactNode;
  count: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  roving: GroupedListItemProps;
  /** An optional registered Left/Right shortcut for closing and opening. */
  foldShortcut?: ShortcutId;
}) {
  return (
    <h2 className="ui-group-header" data-slot="group-header">
      <button
        type="button"
        className="ui-group-toggle"
        {...roving}
        aria-expanded={open}
        aria-keyshortcuts={
          foldShortcut
            ? `${roving["aria-keyshortcuts"]} ${ariaKeyShortcuts(foldShortcut)}`
            : roving["aria-keyshortcuts"]
        }
        onClick={() => onOpenChange(!open)}
        onKeyDown={(event) => {
          if (foldShortcut && matchesShortcut(event, foldShortcut)) {
            event.preventDefault();
            event.stopPropagation();
            const next = event.key === "ArrowRight";
            if (next !== open) onOpenChange(next);
          } else {
            roving.onKeyDown(event);
          }
        }}
      >
        <DesktopIcon
          name={open ? "ChevronDown" : "ChevronRight"}
          size="inherit"
        />
        <span className="ui-group-name">{label}</span> <Count>{count}</Count>
      </button>
    </h2>
  );
}

/** Read state shape consumed by `PagedGroupBody`. */
export interface PagedGroupPage<T> {
  open: boolean;
  loaded: boolean;
  rows: T[];
  failure: FailureDescription | null;
  retry: () => void | Promise<void>;
  more: number;
  showMore: () => void | Promise<void>;
  loadingMore?: boolean;
  retainOnFailure?: boolean;
}

/** Presents the rows, loading status or failure of one lazy group. */
export function PagedGroupBody<T>({
  page,
  loadingText,
  loading,
  noun,
  children,
}: {
  page: PagedGroupPage<T>;
  loadingText?: string;
  loading?: ReactNode;
  noun: string;
  children: (rows: T[]) => ReactNode;
}) {
  const waiting = useWaitingDelay(page.open && !page.loaded && !page.failure);
  if (!page.open) return null;
  return (
    <>
      {page.failure ? (
        <FailureAlert
          size="compact"
          failure={page.failure}
          onRetry={() => void page.retry()}
        />
      ) : null}
      {page.loaded && (!page.failure || page.retainOnFailure !== false) ? (
        children(page.rows)
      ) : !page.failure ? (
        <WaitingGate when={waiting}>
          {loading ??
            (loadingText && (
              <EmptyState
                size="inline"
                role="status"
                description={loadingText}
              />
            ))}
        </WaitingGate>
      ) : null}
      <Pager
        noun={noun}
        more={page.more}
        loading={page.loadingMore ?? false}
        onMore={() => void page.showMore()}
      />
    </>
  );
}
