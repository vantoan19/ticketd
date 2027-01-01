import type { CanvasSlots } from "../canvas/canvas-context";
import { BoxLayer } from "./BoxLayer";
import { CrowdedPanel } from "./CrowdedPanel";
import { FieldSlot } from "./FieldSlot";

/** One object for every Design, so that no screen draws again for it. */
export const COMMENT_SLOTS: CanvasSlots = {
  between: [(screens) => <BoxLayer screens={screens} />],
  bottomCenter: <FieldSlot />,
  overRight: <CrowdedPanel />,
};
