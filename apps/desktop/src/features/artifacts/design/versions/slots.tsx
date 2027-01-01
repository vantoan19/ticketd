import type { CanvasSlots } from "../canvas/canvas-context";
import { SLOTS } from "../changes/slots";
import { AwayNotice } from "../comments/AwayNotice";
import { StayedNotice } from "../changes/StayedNotice";
import { WorkMarks } from "../work/WorkMarks";
import { WorkNotice } from "../work/WorkNotice";
import { TimeLinePlace } from "./TimeLinePlace";

const besideName = (id: string) => (
  <>
    <WorkMarks screen={id} />
    {SLOTS.besideName?.(id)}
  </>
);

/** One object for every Design, so that no screen draws again for it. */
export const DESIGN_SLOTS: CanvasSlots = {
  ...SLOTS,
  besideName,
  overRight: (
    <>
      {SLOTS.overRight}
      <AwayNotice />
      <WorkNotice />
      <StayedNotice />
    </>
  ),
  bottomCenter: <TimeLinePlace>{SLOTS.bottomCenter}</TimeLinePlace>,
};
