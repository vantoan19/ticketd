import { useLayoutEffect, type RefObject } from "react";

/**
 * Keeps what carries `data-keep-size` the same size on the screen in every frame
 * of a zoom. Changing `--k` for the whole canvas would restyle and redraw all of
 * it, so while the view moves `--k` follows in steps and each of these is set on
 * its own. An empty value is scaled by its `scale` property. The value "k" is for
 * the few whose rule computes more than that from `--k`: they get their own.
 */
export function useKeepSize(root: RefObject<HTMLElement | null>, z: number) {
  useLayoutEffect(() => {
    const k = String(1 / z);
    for (const element of root.current?.querySelectorAll<HTMLElement>(
      "[data-keep-size]",
    ) ?? []) {
      if (element.dataset.keepSize === "k") element.style.setProperty("--k", k);
      else element.style.scale = k;
    }
  }, [root, z]);
}
