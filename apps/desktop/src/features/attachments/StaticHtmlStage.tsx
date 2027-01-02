import {
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type Ref,
  type RefObject,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { prepareReport } from "./html-report";

/**
 * Key events inside a sandboxed frame never reach the viewer, so Esc, J and K
 * would go dead the moment the report is clicked. The frame cannot be given a
 * script to forward them without weakening its isolation. Instead, when a click
 * moves focus into the frame, focus goes straight back to the stage: wheel,
 * touch and scrollbar scrolling and mouse selection need no focus and carry on.
 * Tab stays in the containing stage so Escape can return to the conversation.
 */
function useFocusStaysOutside(
  frame: RefObject<HTMLIFrameElement | null>,
  active: boolean,
) {
  useEffect(() => {
    if (!active) return;
    let check: ReturnType<typeof setTimeout> | undefined;
    const onBlur = () => {
      // Focus arrives in the frame after the window's blur; look once it settled.
      clearTimeout(check);
      check = setTimeout(() => {
        const element = frame.current;
        if (!element || document.activeElement !== element) return;
        // The window itself losing focus is not a click into the frame.
        if (!document.hasFocus()) return;
        const holder =
          element.parentElement?.closest<HTMLElement>("[tabindex]");
        holder?.focus({ preventScroll: true });
      }, 0);
    };
    window.addEventListener("blur", onBlur);
    return () => {
      clearTimeout(check);
      window.removeEventListener("blur", onBlur);
    };
  }, [active, frame]);
}

/** A passive HTML page, from sent or working bytes. */
export function StaticHtmlStage({
  title,
  content,
  renderUnusable,
  quickLook = false,
  capturePaneSize,
  workingFile = false,
}: {
  title: string;
  content: string;
  renderUnusable: (reason: string) => ReactNode;
  quickLook?: boolean | undefined;
  capturePaneSize?: Ref<() => void> | undefined;
  workingFile?: boolean | undefined;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const popupFrame = useRef<HTMLIFrameElement>(null);
  const [paneSize, setPaneSize] = useState<{ width: number; height: number }>();
  useImperativeHandle(
    capturePaneSize,
    () => () => {
      const element = frame.current;
      if (element)
        setPaneSize({
          width: element.offsetWidth,
          height: element.offsetHeight,
        });
    },
    [],
  );
  useFocusStaysOutside(frame, !quickLook);
  useFocusStaysOutside(popupFrame, quickLook);
  const report = useMemo(
    () => prepareReport(content, workingFile),
    [content, workingFile],
  );
  if (report.unusable)
    return renderUnusable(
      report.scripts || report.external
        ? "This report needs scripts or files outside the preview."
        : "This report has no content ticketd can display.",
    );
  const reportFrame = {
    "aria-label": `Report: ${title}`,
    tabIndex: -1,
    sandbox: "",
    referrerPolicy: "no-referrer",
    srcDoc: report.srcdoc,
  } as const;
  return (
    <div className="relative flex min-h-0 min-w-0 flex-1 flex-col">
      {(report.scripts || report.external) && (
        <p className="m-0 flex min-h-9 shrink-0 items-center gap-2 px-4">
          <DesktopIcon name="Info" className="size-3.5 shrink-0" />
          Scripts and online images are off in this preview.
        </p>
      )}
      <iframe
        ref={frame}
        className={
          quickLook
            ? "invisible absolute border-0"
            : "min-h-0 w-full flex-1 border-0"
        }
        style={quickLook ? paneSize : undefined}
        inert={quickLook}
        aria-hidden={quickLook || undefined}
        {...reportFrame}
      />
      {quickLook && (
        // Keep the scriptless pane frame at its original size and reading position.
        <iframe
          ref={popupFrame}
          className="min-h-0 w-full flex-1 border-0"
          {...reportFrame}
        />
      )}
    </div>
  );
}
