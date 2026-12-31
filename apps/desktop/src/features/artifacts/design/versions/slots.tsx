import type { CanvasSlots } from "../canvas/canvas-context";
import { COMMENT_SLOTS } from "../comments/slots";
import { TimeLinePlace } from "./TimeLinePlace";

// One object each for every Design, so that no screen draws again for them.
export const DESIGN_SLOTS: CanvasSlots = {
  ...COMMENT_SLOTS,
  bottomCenter: (
    <TimeLinePlace>{COMMENT_SLOTS.bottomCenter}</TimeLinePlace>
  ),
};
/** For a canvas without comments. */
export const PLAIN_SLOTS: CanvasSlots = { bottomCenter: <TimeLinePlace /> };
