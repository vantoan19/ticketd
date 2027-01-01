/**
 * The comment goes to where it waits: a small dot runs from the part's corner to
 * the field, or beside a Chat to the comments above its box. With reduced motion
 * nothing travels.
 */
const WAITS =
  ".design-foot .design-field button[aria-expanded], .chat-notes-tray";

export function travel(from: DOMRect | null, canvas: Element | null) {
  if (!from || !canvas) return;
  if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
  // The field draws once what waits is read again.
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      const to = (
        canvas.querySelector(WAITS) ?? document.querySelector(WAITS)
      )?.getBoundingClientRect();
      if (!to) return;
      const frame = canvas.getBoundingClientRect();
      const dot = document.createElement("span");
      dot.className = "design-dot";
      dot.setAttribute("aria-hidden", "true");
      canvas.append(dot);
      if (!dot.animate) return dot.remove();
      const at = (x: number, y: number) =>
        `translate(${x - frame.left}px, ${y - frame.top}px)`;
      const end = at(to.left + 14, to.top + to.height / 2);
      dot.animate(
        [
          { transform: at(from.right + 18, from.top), opacity: 1 },
          { transform: end, opacity: 1, offset: 0.85 },
          { transform: end, opacity: 0 },
        ],
        { duration: 440, easing: "cubic-bezier(0.65, 0, 0.35, 1)" },
      ).onfinish = () => dot.remove();
    }),
  );
}
