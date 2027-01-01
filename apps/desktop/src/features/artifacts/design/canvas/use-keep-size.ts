/**
 * Keeps what carries `data-keep-size` the same size on the screen in every frame
 * of a zoom. Changing `--k` for the whole canvas would restyle and redraw all of
 * it, so while the view moves `--k` follows in steps and each of these is set on
 * its own. An empty value is scaled by its `scale` property. The value "k" is for
 * the few whose rule computes more than that from `--k`: they get their own.
 */
/** A note whose letters would be drawn under 5px shows its colored area only. */
const BLANK = 0.38;

export function keepSize(root: HTMLElement, z: number) {
  const k = String(1 / z);
  for (const element of root.querySelectorAll<HTMLElement>(
    "[data-keep-size]",
  )) {
    if (element.dataset.keepSize === "k") element.style.setProperty("--k", k);
    else element.style.scale = k;
    const { noteFit } = element.dataset;
    if (noteFit)
      element.toggleAttribute("data-blank", Number(noteFit) < BLANK / z);
  }
}
