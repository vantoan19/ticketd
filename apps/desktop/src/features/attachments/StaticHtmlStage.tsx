import {
  useEffect,
  useMemo,
  useRef,
  type ReactNode,
  type RefObject,
} from "react";
import { Info } from "lucide-react";
import { prepareReport } from "./html-report";

/**
 * Key events inside a sandboxed frame never reach the viewer, so Esc, J and K
 * would go dead the moment the report is clicked. The frame cannot be given a
 * script to forward them without weakening its isolation. Instead, when a click
 * moves focus into the frame, focus goes straight back to the stage: wheel,
 * touch and scrollbar scrolling and mouse selection need no focus and carry on.
 * A person who Tabs into the frame chose it (arrow and Space scrolling need its
 * focus), so that arrival is left alone.
 */
const TAB_ARRIVAL_MS = 150;
function useFocusStaysOutside(frame: RefObject<HTMLIFrameElement | null>) {
  useEffect(() => {
    let tabbedAt = Number.NEGATIVE_INFINITY;
    const noteTab = (event: KeyboardEvent) => {
      if (event.key === "Tab") tabbedAt = event.timeStamp;
    };
    const onBlur = (blur: Event) => {
      // Focus arrives in the frame after the window's blur; look once it settled.
      setTimeout(() => {
        const element = frame.current;
        if (!element || document.activeElement !== element) return;
        // The window itself losing focus is not a click into the frame.
        if (!document.hasFocus()) return;
        if (blur.timeStamp - tabbedAt < TAB_ARRIVAL_MS) return;
        const holder =
          element.parentElement?.closest<HTMLElement>("[tabindex]");
        holder?.focus({ preventScroll: true });
      }, 0);
    };
    document.addEventListener("keydown", noteTab, true);
    window.addEventListener("blur", onBlur);
    return () => {
      document.removeEventListener("keydown", noteTab, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [frame]);
}

/** A sent Chat file is a bounded snapshot owned by that Chat. */
export function StaticHtmlStage({
  title,
  content,
  renderUnusable,
}: {
  title: string;
  content: string;
  renderUnusable: (reason: string) => ReactNode;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  useFocusStaysOutside(frame);
  const report = useMemo(() => prepareReport(content), [content]);
  if (report.unusable)
    return renderUnusable(
      report.scripts || report.external
        ? "This report needs scripts or files outside the preview."
        : "This report has no content ticketd can display.",
    );
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      {(report.scripts || report.external) && (
        <p className="m-0 flex min-h-9 shrink-0 items-center gap-2 px-4">
          <Info aria-hidden="true" className="size-3.5 shrink-0" />
          Scripts and online images are off in this preview.
        </p>
      )}
      <iframe
        ref={frame}
        className="min-h-0 w-full flex-1 border-0"
        aria-label={`Report: ${title}`}
        sandbox=""
        referrerPolicy="no-referrer"
        srcDoc={report.srcdoc}
      />
    </div>
  );
}
