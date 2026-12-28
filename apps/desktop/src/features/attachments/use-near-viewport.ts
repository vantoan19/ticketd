import { useEffect, useRef, useState } from "react";

/**
 * Whether an element has come within one screen of the viewport. It stays true
 * once it has, so a thumbnail that has loaded is never thrown away by scrolling
 * back. With `follow` it turns false again when the element leaves: `"screen"`, for
 * what is costly to keep, when it is more than a screen away in whatever scrolls it;
 * `"pane"`, for what is still waiting, as soon as it is past the edge of its pane. A
 * hidden page keeps what it shows. Without IntersectionObserver the element counts as near.
 */
export function useNearViewport<T extends Element>(
  follow: "screen" | "pane" | false = false,
) {
  const ref = useRef<T>(null);
  const supported = typeof IntersectionObserver !== "undefined";
  const [near, setNear] = useState(!supported);
  // Without `scrollMargin`, an element just past the edge of its pane counts as far.
  const margin = follow === "screen";
  const follows =
    Boolean(follow) &&
    supported &&
    (!margin || "scrollMargin" in IntersectionObserver.prototype);
  const settled = !supported || (near && !follows);
  useEffect(() => {
    const element = ref.current;
    if (settled || !element) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const latest = entries.at(-1)!;
        if (!follows) {
          if (entries.some((entry) => entry.isIntersecting)) setNear(true);
        } else if (latest.isIntersecting) setNear(true);
        else if (latest.boundingClientRect.width > 0) setNear(false);
      },
      {
        rootMargin: "100% 0px",
        ...(follows && margin && { scrollMargin: "100% 0px" }),
      },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [settled, follows, margin]);
  return [ref, near] as const;
}
