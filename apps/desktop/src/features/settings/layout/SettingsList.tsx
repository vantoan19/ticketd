import {
  useImperativeHandle,
  useRef,
  type ComponentProps,
  type ReactNode,
  type Ref,
} from "react";
import { ChevronRight } from "@/features/settings/icons";
import { cn } from "cn";
import { Button } from "@/components/ui/button";
import { IconTile } from "@/components/ui/icon-tile";
import "./settings-layout.css";

/** A surface of rows divided by hairlines, with an optional `SettingsListFooter`. */
export function SettingsList({
  children,
  className,
  footerTone,
  ...props
}: React.ComponentProps<"div"> & { footerTone?: "recessed" }) {
  return (
    <div
      className={cn("settings-list", className)}
      data-footer={footerTone}
      {...props}
    >
      {children}
    </div>
  );
}

/**
 * One row: an optional leading tile, a title (14/500) with a description
 * (12/16 muted), and a trailing control. At least 64px tall.
 * - `center` (default) aligns the slots on the middle.
 * - `top` aligns them on the first line, for switches and wrapping text.
 * - `stacked` puts `children`, a full-width control, under the text.
 *
 * `onOpen` makes the row clickable outside its controls. A separate button
 * (a chevron by default, or an `openText` or `openControl` action) is the keyboard stop
 * and the focus target when returning to the row.
 */
export function SettingsRow({
  ref,
  className,
  leading,
  title,
  description,
  titleId,
  descriptionId,
  trailing,
  detail,
  variant = "center",
  role,
  tight = false,
  onOpen,
  onClick,
  openDisabled = false,
  openLabel,
  openText,
  openButtonRef,
  openControl,
  children,
  ...props
}: Omit<ComponentProps<"div">, "title" | "role"> & {
  leading?: ReactNode;
  title?: ReactNode;
  description?: ReactNode;
  /** Lets a control name itself by the title with `aria-labelledby`. */
  titleId?: string;
  descriptionId?: string;
  trailing?: ReactNode;
  /** Metadata between the title and the row actions. */
  detail?: ReactNode;
  variant?: "center" | "top" | "stacked";
  /** `listitem` when the parent `SettingsList` is a labelled `role="list"`. */
  role?: "listitem";
  /** A 48px row for short one-line items such as a shortcut. */
  tight?: boolean;
  /** Opens what the row stands for, in place. The built-in button needs `openLabel`. */
  onOpen?: (button: HTMLButtonElement | null) => void;
  /** Keeps the opener visible while blocking interaction with the row. */
  openDisabled?: boolean;
  /** Accessible name of the opener, e.g. "Open Claude Code". */
  openLabel?: string;
  /** Visible label when the opener needs to read as an action. */
  openText?: string;
  /** Lets an opened dialog return focus to its row's opener. */
  openButtonRef?: Ref<HTMLButtonElement>;
  /** An alternate keyboard control for a row that opens when clicked. */
  openControl?: ReactNode;
}) {
  const openButton = useRef<HTMLButtonElement>(null);
  useImperativeHandle<HTMLButtonElement | null, HTMLButtonElement | null>(
    openButtonRef,
    () => openButton.current,
  );
  const openerProps = {
    type: "button" as const,
    disabled: openDisabled,
    "aria-label": openLabel,
    ref: openButton,
    onClick: (event: React.MouseEvent<HTMLButtonElement>) =>
      onOpen?.(event.currentTarget),
  };
  const openRow = openDisabled ? undefined : onOpen;
  return (
    <div
      {...props}
      ref={ref}
      className={cn("settings-list-row", className)}
      data-variant={variant}
      data-tight={tight || undefined}
      data-openable={openRow ? "" : undefined}
      role={role}
      onClick={
        openRow
          ? (event) => {
              onClick?.(event);
              const target = event.target as Element;
              if (
                !event.defaultPrevented &&
                event.currentTarget.contains(target) &&
                !target.closest(
                  "button, a, input, select, textarea, label, summary, [role='switch'], [contenteditable]",
                )
              )
                openRow(openButton.current);
            }
          : onClick
      }
    >
      {leading}
      <div className="settings-list-row-main">
        {/* Divs, not paragraphs: a title or description may hold a block, such
            as a loading skeleton, and a block cannot sit inside a <p>. */}
        {title && (
          <div className="settings-list-row-title" id={titleId}>
            {title}
          </div>
        )}
        {description && (
          <div className="settings-list-row-description" id={descriptionId}>
            {description}
          </div>
        )}
        {children}
      </div>
      {detail && <div className="settings-list-row-detail">{detail}</div>}
      {(trailing || onOpen || openControl) && (
        <div className="settings-list-row-trailing">
          {trailing}
          {openControl ??
            (onOpen &&
              (openText ? (
                <Button variant="outline" size="sm" {...openerProps}>
                  {openText}
                </Button>
              ) : (
                <button className="settings-row-open" {...openerProps}>
                  <ChevronRight size={16} aria-hidden="true" />
                </button>
              )))}
        </div>
      )}
    </div>
  );
}

/** A row's leading icon: the shared IconTile. In a list every row has one or none does. */
export function SettingsRowTile({ children }: { children: ReactNode }) {
  return <IconTile>{children}</IconTile>;
}

/** A transparent hairline strip at the foot of a list: status text, with actions at the end. */
export function SettingsListFooter({
  children,
  actions,
}: {
  children?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div data-slot="settings-list-footer" className="settings-list-footer">
      <div className="settings-list-footer-text">{children}</div>
      {actions && <div className="settings-list-footer-actions">{actions}</div>}
    </div>
  );
}
