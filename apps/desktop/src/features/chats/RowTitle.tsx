import { useLayoutEffect, useRef, useState } from "react";

/**
 * A row's title. While searching, the matching words are underlined, and the
 * words before them give way until the match shows.
 */
export function RowTitle({
  title,
  query,
  identityName,
}: {
  title: string;
  query: string;
  identityName: string;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const mark = useRef<HTMLElement>(null);
  const [width, setWidth] = useState(0);
  const at = query ? title.toLowerCase().indexOf(query) : -1;
  const key = `${title}|${query}|${width}`;
  const [fit, setFit] = useState({ key, dropped: 0 });
  const dropped = fit.key === key ? fit.dropped : 0;
  let before = title.slice(0, Math.max(at, 0));
  for (let word = 0; word < dropped; word += 1)
    before = before.replace(/^\S*\s*/, "");

  useLayoutEffect(() => {
    const element = ref.current;
    if (!element || at < 0 || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => setWidth(element.clientWidth));
    observer.observe(element);
    return () => observer.disconnect();
  }, [at]);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element || !mark.current || !before.trim()) return;
    const end = element.getBoundingClientRect().right - 14;
    if (mark.current.getBoundingClientRect().right > end)
      setFit({ key, dropped: dropped + 1 });
  }, [before, dropped, key]);

  return (
    <span ref={ref} className="chat-row-title">
      {at < 0 ? (
        title
      ) : (
        <span className="chat-row-found">
          {dropped > 0 && "… "}
          {before}
          <mark ref={mark} className="ui-command-match">
            {title.slice(at, at + query.length)}
          </mark>
          {title.slice(at + query.length)}
        </span>
      )}
      <span className="sr-only">, {identityName},</span>
    </span>
  );
}
