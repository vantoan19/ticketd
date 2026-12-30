import { cloneElement, isValidElement, useRef, type ReactNode } from "react";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useMenuParts } from "@/components/ui/menu-parts";
import { SidebarMenuButton, SidebarMenuItem } from "@/components/ui/sidebar";
import { Tooltip } from "@/components/ui/tooltip";
import type { SidebarListRead } from "./use-sidebar-lists";

export type SidebarNavAction = {
  label: string;
  icon: ReactNode;
  run: () => void;
  disabled?: boolean;
  reason?: string;
};

export type CollapsedGroupEntry = {
  id: string;
  name: string;
  icon: ReactNode;
  active: boolean;
  onSelect: () => void;
  count?: string;
  reviewCount?: number;
};

export function SidebarNavRows({
  onOpen,
  action,
}: {
  onOpen: () => void;
  action?: SidebarNavAction | undefined;
}) {
  const { Item, Shortcut } = useMenuParts();
  return (
    <>
      <Item onSelect={onOpen}>
        <DesktopIcon name="ArrowUpRight" />
        Open
        <Shortcut>↵</Shortcut>
      </Item>
      {action && (
        <Item
          disabled={action.disabled ?? false}
          {...(action.reason && { reason: action.reason })}
          onSelect={action.run}
        >
          {action.icon}
          {action.label}
        </Item>
      )}
    </>
  );
}

/**
 * A group on the folded rail: one icon that opens a menu of the group's
 * entries, so the rail holds a few fixed destinations and never scrolls. The
 * menu is headed by the group's name, gives each entry its row's icon, marks
 * the current one with a check, and ends with the group's page.
 */
export function CollapsedGroupMenu({
  label,
  icon,
  entries,
  read,
  manage,
}: {
  label: string;
  icon: DesktopIconName;
  entries: CollapsedGroupEntry[];
  read: SidebarListRead;
  manage: { label: string; current: boolean; onSelect: () => void };
}) {
  const directory = useRef<HTMLDivElement>(null);
  const current = entries.find((entry) => entry.active);
  const name = current ? `${label}, ${current.name}` : label;
  return (
    <SidebarMenuItem>
      <DropdownMenu>
        <Tooltip content={name} side="right">
          <DropdownMenuTrigger asChild>
            <SidebarMenuButton
              isActive={!!current || manage.current}
              aria-label={name}
            >
              <DesktopIcon name={icon} />
            </SidebarMenuButton>
          </DropdownMenuTrigger>
        </Tooltip>
        <DropdownMenuContent
          side="right"
          align="start"
          data-menu="sidebar-group"
        >
          <DropdownMenuLabel>{label}</DropdownMenuLabel>
          {read.failure ? (
            <>
              <DropdownMenuLabel role="status">
                {read.failure.title}
              </DropdownMenuLabel>
              {read.failure.action === "retry" && (
                <DropdownMenuItem
                  onSelect={(event) => {
                    event.preventDefault();
                    directory.current?.focus({ preventScroll: true });
                    void read.retry();
                  }}
                >
                  <DesktopIcon name="RotateCw" size={14} />
                  Retry
                </DropdownMenuItem>
              )}
            </>
          ) : (
            entries.length === 0 && (
              <DropdownMenuLabel role="status">
                {read.known
                  ? `No ${label.toLowerCase()} yet`
                  : `Loading ${label}`}
              </DropdownMenuLabel>
            )
          )}
          <DropdownMenuRadioGroup value={current?.id ?? ""}>
            {entries.map((entry) => (
              <DropdownMenuRadioItem
                key={entry.id}
                value={entry.id}
                onSelect={entry.onSelect}
              >
                {/* A menu row draws its icon at 14px; the row's is 16px. */}
                {isValidElement<{ size: number }>(entry.icon) &&
                entry.icon.type === DesktopIcon
                  ? cloneElement(entry.icon, { size: 14 })
                  : entry.icon}
                {entry.name}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
          <DropdownMenuSeparator />
          <DropdownMenuItem ref={directory} onSelect={manage.onSelect}>
            <DesktopIcon name="Rows3" size={14} />
            {manage.label}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </SidebarMenuItem>
  );
}
