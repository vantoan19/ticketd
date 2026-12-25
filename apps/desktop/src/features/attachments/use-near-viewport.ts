import { useEffect, useRef, useState } from "react";

/**
 * Whether an element has come within one screen of the viewport. It stays true
 * once it has, so a thumbnail that has loaded is never thrown away by scrolling
 * back. With `follow`, for what is costly to keep, it turns false again when the
 * element is more than a screen away in whatever scrolls it; a hidden page keeps what
 * it shows. Without IntersectionObserver the element counts as near.
 */
export function useNearViewport<T extends Element>(follow = false) {
  const ref = useRef<T>(null);
  const supported = typeof IntersectionObserver !== "undefined";
  const [near, setNear] = useState(!supported);
  // Without `scrollMargin`, an element just past the edge of its pane counts as far.
  const follows =
    follow && supported && "scrollMargin" in IntersectionObserver.prototype;
  const settled = !supported || (near && !follows);
  useEffect(() => {
    const element = ref.current;
    if (settled || !element) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const latest = entries.at(-1)!;
        if (!follows) {
          if (entries.some((entry) => entry.isIntersecting)) setNear(true);
        } else if (latest.boundingClientRect.width > 0)
          setNear(latest.isIntersecting);
      },
      {
        rootMargin: "100% 0px",
        ...(follows && { scrollMargin: "100% 0px" }),
      },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [settled, follows]);
  return [ref, near] as const;
}
