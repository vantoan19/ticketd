import { useLayoutEffect, useRef, useState } from "react";
import { Bot } from "@/lib/icons";

const AGENTS = /^(\d+) (?:sub-)?agents?$/;

/**
 * Line two's detail. When it is too long it drops the current step, then turns
 * "4 sub-agents" into the icon and the number. A step with no sub-agents beside
 * a working row, or with no room to say anything, is not shown at all.
 */
export function FittedDetail({
  detail,
  working,
  preserveDetail = false,
  separator = true,
}: {
  detail: string;
  working: boolean;
  preserveDetail?: boolean;
  separator?: boolean;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const [width, setWidth] = useState(0);
  // Words measured before the font arrives are measured again.
  const [fonts, setFonts] = useState(false);
  const key = `${detail}|${width}|${fonts}`;
  const [fit, setFit] = useState({ key, level: 0 });
  const level = !preserveDetail && fit.key === key ? fit.level : 0;
  const first = detail.split(" · ")[0] ?? detail;
  const agents = AGENTS.exec(first)?.[1];
  useLayoutEffect(() => {
    const row = ref.current?.closest(".chat-row-sub");
    if (!row || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => setWidth(row.clientWidth));
    observer.observe(row);
    let mounted = true;
    void document.fonts?.ready.then(() => mounted && setFonts(true));
    return () => {
      mounted = false;
      observer.disconnect();
    };
  }, []);
  useLayoutEffect(() => {
    const element = ref.current;
    if (
      preserveDetail ||
      !element ||
      element.scrollWidth <= element.clientWidth + 1
    )
      return;
    let next: number | null = null;
    if (agents) next = level < 2 ? level + 1 : null;
    else if (level === 0 && (working || element.clientWidth < 48)) next = 3;
    if (next === null) return;
    const frame = requestAnimationFrame(() => setFit({ key, level: next }));
    return () => cancelAnimationFrame(frame);
  }, [agents, key, level, preserveDetail, working]);
  return (
    <span
      ref={ref}
      className="chat-status-detail"
      data-fit=""
      hidden={level === 3}
    >
      {separator && "\u00a0· "}
      {level === 0 || level === 3 ? (
        detail
      ) : level === 1 ? (
        first
      ) : (
        <>
          <span className="chat-status-count" aria-hidden>
            <Bot />
            {agents}
          </span>
          <span className="sr-only">{first}</span>
        </>
      )}
    </span>
  );
}
