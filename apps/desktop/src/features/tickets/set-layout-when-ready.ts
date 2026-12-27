import type { GroupImperativeHandle, Layout } from "react-resizable-panels";

/**
 * Sets a panel group's layout once the group holds exactly the layout's
 * panels. A panel registers a frame after it mounts or unmounts, and
 * `setLayout` throws ("Invalid N panel layout") on a layout naming a
 * different set of panels. Gives up after `frames` frames. Returns a cancel.
 */
export function setLayoutWhenReady(
  group: { readonly current: GroupImperativeHandle | null },
  layout: Layout,
  frames = 10,
) {
  let frame = 0;
  const wanted = Object.keys(layout);
  const run = (left: number) => {
    const handle = group.current;
    if (!handle) return;
    const current = Object.keys(handle.getLayout());
    if (
      current.length === wanted.length &&
      wanted.every((id) => current.includes(id))
    ) {
      handle.setLayout(layout);
      return;
    }
    if (left > 0) frame = window.requestAnimationFrame(() => run(left - 1));
  };
  run(frames);
  return () => window.cancelAnimationFrame(frame);
}
