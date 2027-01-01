import type { CanvasSlots } from "../canvas/canvas-context";
import { COMMENT_SLOTS } from "../comments/slots";
import { FieldSlot } from "../comments/FieldSlot";
import { WorkMarks } from "./WorkMarks";
import { WorkNotice } from "./WorkNotice";

const besideName = (id: string) => <WorkMarks screen={id} />;

/** One object each, so that no screen draws again for it. */
export const WORK_SLOTS: CanvasSlots = {
  besideName,
  bottomCenter: <FieldSlot />,
  overRight: <WorkNotice />,
};
export const COMMENT_AND_WORK_SLOTS: CanvasSlots = {
  ...COMMENT_SLOTS,
  ...WORK_SLOTS,
};
