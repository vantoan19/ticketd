import type { CanvasSlots } from "../canvas/canvas-context";
import { SLOTS } from "../changes/slots";
import { TimeLinePlace } from "./TimeLinePlace";

/** One object for every Design, so that no screen draws again for it. */
export const DESIGN_SLOTS: CanvasSlots = {
  ...SLOTS,
  bottomCenter: <TimeLinePlace>{SLOTS.bottomCenter}</TimeLinePlace>,
};
