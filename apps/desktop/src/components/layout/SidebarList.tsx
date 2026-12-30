import { useLayoutEffect, useRef, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
} from "@/components/ui/sidebar";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { SidebarListKind } from "@/lib/preferences";
import type { SidebarLists } from "./use-sidebar-lists";

export type SidebarListRead = {
  known: boolean;
  failure: FailureDescription | null;
  retry: () => Promise<void>;
};

const emptyMessage: Record<SidebarListKind, string> = {
  agents: "No personal agents yet",
  projects: "No projects yet",
  plans: "No plans yet",
};

const buttonForLabel = (anchor: HTMLElement) => anchor.closest("button");

export function SidebarRecordLabel({ name }: { name: string }) {
  return (
    <Tooltip content={name} overflowOnly focusTarget={buttonForLabel}>
      <span className="sidebar-label">{name}</span>
    </Tooltip>
  );
}

export function SidebarList<
  T extends { id: string; name: string; reviewCount?: number },
>({
  kind,
  label,
  visible,
  hidden,
  selected,
  read,
  lists,
  row,
  extra,
  onError,
}: {
  kind: SidebarListKind;
  label: string;
  visible: readonly T[];
  hidden: readonly T[];
  selected: string | null;
  read: SidebarListRead;
  lists: SidebarLists;
  row: (entry: T) => ReactNode;
  extra?: ReactNode;
  onError: (message: string) => void;
}) {
  const menu = useRef<HTMLUListElement>(null);
  const pendingFocus = useRef<{
    id: string;
    pin?: boolean;
    scroll?: { element: HTMLElement; top: number };
  } | null>(null);
  useLayoutEffect(() => {
    const focus = pendingFocus.current;
    if (!focus) return;
    pendingFocus.current = null;
    const item = Array.from(menu.current?.children ?? []).find(
      (element) => element.getAttribute("data-sidebar-record") === focus.id,
    );
    const target =
      item?.querySelector<HTMLElement>(
        focus.pin ? "[data-sidebar-pin]" : '[data-slot="sidebar-menu-button"]',
      ) ??
      menu.current
        ?.closest(".sidebar-group")
        ?.querySelector<HTMLElement>(".sidebar-heading-link");
    target?.focus({ preventScroll: true });
    if (focus.scroll) focus.scroll.element.scrollTop = focus.scroll.top;
  });

  const revealed = lists.revealed.has(kind);
  const rows = lists.workspaceId
    ? revealed
      ? [...visible, ...hidden]
      : visible
    : [];
  const firstHidden = lists.workspaceId && !revealed && hidden[0];
  const waiting = firstHidden
    ? hidden.filter((entry) => entry.reviewCount).length
    : 0;
  const failure = lists.workspaceId ? read.failure : lists.ownerFailure;
  const loading = !read.known || !lists.workspaceId;
  return (
    <nav aria-label={label} className="sidebar-nav">
      <SidebarMenu ref={menu}>
        {failure && (
          <SidebarMenuItem data-sidebar-dismiss="false">
            <FailureAlert
              failure={failure}
              size="compact"
              onRetry={lists.workspaceId ? read.retry : lists.retry}
            />
          </SidebarMenuItem>
        )}
        {!failure && (loading || rows.length === 0) && (
          <SidebarMenuItem data-sidebar-list-hint="">
            {loading ? (
              <span role="status">
                <Spinner />
                <span className="sr-only">Loading {label}</span>
              </span>
            ) : (
              emptyMessage[kind]
            )}
          </SidebarMenuItem>
        )}
        {rows.map((entry) => {
          const pinned = lists.pins?.[kind]?.includes(entry.id) ?? false;
          return (
            <SidebarMenuItem key={entry.id} data-sidebar-record={entry.id}>
              {row(entry)}
              <IconButton
                aria-pressed={pinned}
                label={`${pinned ? "Unpin" : "Pin"} ${entry.name}`}
                size="icon-row-action"
                data-sidebar-pin=""
                data-sidebar-dismiss="false"
                onClick={(event) => {
                  const focused =
                    document.activeElement === event.currentTarget;
                  if (!lists.togglePin(kind, entry.id, !pinned)) {
                    onError(
                      "Couldn't save the sidebar pin. This window can't store preferences right now.",
                    );
                    return;
                  }
                  if (focused)
                    pendingFocus.current = { id: entry.id, pin: true };
                  onError("");
                }}
              >
                <DesktopIcon name="Pin" size={14} />
              </IconButton>
            </SidebarMenuItem>
          );
        })}
        {firstHidden && (
          <SidebarMenuItem data-sidebar-more="">
            <SidebarMenuButton
              aria-expanded={false}
              data-sidebar-dismiss="false"
              onClick={() => {
                const element =
                  menu.current?.closest<HTMLElement>(".sidebar-body");
                pendingFocus.current = {
                  id: firstHidden.id,
                  ...(element && {
                    scroll: { element, top: element.scrollTop },
                  }),
                };
                lists.reveal(kind, selected);
              }}
            >
              <DesktopIcon name="ChevronDown" />{" "}
              <span className="sidebar-label">Show {hidden.length} more</span>
              {!!waiting && (
                <>
                  <Tooltip
                    content={`${waiting} of these Plans have work to review`}
                  >
                    <span className="sidebar-count" aria-hidden="true">
                      <StatusDot tone="attention" size={6} />
                      {waiting}
                    </span>
                  </Tooltip>
                  <span className="sr-only">
                    , {waiting} with work to review
                  </span>
                </>
              )}
            </SidebarMenuButton>
          </SidebarMenuItem>
        )}
        {extra}
      </SidebarMenu>
    </nav>
  );
}
