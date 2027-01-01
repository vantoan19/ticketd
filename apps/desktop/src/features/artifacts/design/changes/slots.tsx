import type { CanvasSlots } from "../canvas/canvas-context";
import { COMMENT_SLOTS } from "../comments/slots";
import { ChangesMarks } from "./ChangesMarks";

/** One object for every Design, so that no screen draws again for it. */
export const SLOTS: CanvasSlots = {
  ...COMMENT_SLOTS,
  marks: (item, open) => <ChangesMarks item={item} {...open} />,
};
