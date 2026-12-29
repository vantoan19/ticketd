import { useCallback, useLayoutEffect, useRef, type RefObject } from "react";

export const compactPopoverRowControl =
  "[data-slot='compact-popover-primary'], [data-slot='disclosure'][data-variant='compact-list'] > button";

export function compactPopoverRows(content: HTMLElement | null) {
  return [
    ...(content?.querySelectorAll<HTMLElement>(compactPopoverRowControl) ?? []),
  ].filter((row) => !row.closest("[inert]"));
}

export type CompactPopoverFocus = number | null;

/** Keep focus in a work list as live rows disappear. */
export function useCompactPopoverFocus(
  heldRef?: RefObject<CompactPopoverFocus>,
) {
  const localRef = useRef<CompactPopoverFocus>(null);
  const heldIndexRef = heldRef ?? localRef;
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const noteLeaving = useCallback(
    (element: HTMLElement | null) => {
      if (!element) return;
      return () => {
        if (!element.contains(document.activeElement)) return;
        const primary = element.querySelector<HTMLElement>(
          compactPopoverRowControl,
        );
        heldIndexRef.current = primary
          ? Math.max(
              0,
              compactPopoverRows(
                element.closest('[data-slot="popover-content"]'),
              ).indexOf(primary),
            )
          : 0;
      };
    },
    [heldIndexRef],
  );
  const attachTrigger = useCallback(
    (element: HTMLButtonElement | null) => {
      triggerRef.current = element;
      const note = noteLeaving(element);
      return () => {
        note?.();
        triggerRef.current = null;
      };
    },
    [noteLeaving],
  );

  useLayoutEffect(() => {
    const index = heldIndexRef.current;
    if (index === null) return;
    heldIndexRef.current = null;
    if (document.activeElement && document.activeElement !== document.body)
      return;
    const rows = compactPopoverRows(contentRef.current);
    (rows[Math.min(index, rows.length - 1)] ?? triggerRef.current)?.focus();
  });

  const attachContent = useCallback((element: HTMLDivElement | null) => {
    contentRef.current = element;
  }, []);
  const getTrigger = useCallback(() => triggerRef.current, []);

  return { attachTrigger, attachContent, getTrigger, noteLeaving };
}
