import { useLayoutEffect, useState, type RefObject } from "react";
import { layoutFlow } from "./canvas-layout";
import type { AutomationStep } from "./client";
import { flowSteps } from "./runs-model";

/**
 * How a flow's cards are sized for the room. A card in a run also says where the
 * step stands, on a line of its own. A canvas under 540 high takes lower cards,
 * and the cards narrow or widen with the canvas.
 */
export function useCardSize(
  canvas: RefObject<HTMLDivElement | null>,
  steps: AutomationStep[],
) {
  const [[width, height], setSize] = useState<[number, number]>([0, 0]);
  useLayoutEffect(() => {
    const flow = canvas.current?.querySelector(".react-flow");
    if (!flow) return;
    const measure = () => {
      const next: [number, number] = [flow.clientWidth, flow.clientHeight];
      if (next[0] && next[1])
        setSize((size) =>
          size[0] === next[0] && size[1] === next[1] ? size : next,
        );
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(flow);
    return () => observer.disconnect();
  }, [canvas]);
  const short = height > 0 && height < 540;
  const card = short ? 62 : 96;
  const gap = short ? 28 : 56;
  const bottom = short
    ? layoutFlow(flowSteps(steps), card, gap).items.reduce(
        (most, item) =>
          item.kind === "card" ? Math.max(most, item.y + card) : most,
        0,
      )
    : 0;
  const zoom = bottom ? Math.min(1, Math.max(0.62, (height - 20) / bottom)) : 1;
  // Two cards side by side take 528.
  const scale = width
    ? Math.min(1.15, Math.max(0.75, (width - 32) / (528 * zoom)))
    : 1;
  return {
    card,
    gap,
    scale,
    short,
    slim: scale * zoom < 0.96,
    measured: width > 0,
    // The layout places cards as wide as CARD_WIDTH, which is a scale of 1.15.
    across: scale / 1.15,
  };
}
