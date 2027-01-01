import type { DesignMissing } from "@/lib/api/bindings/DesignMissing";
/** What every screen on the canvas may ask for. It stays the same while you move. */
import { createContext, type ReactNode } from "react";
import type { Target } from "../CommentSurface";
import type { WordsBoard } from "../hand/ScreenWords";
import type { Destination } from "../design-model";
import type { PlacedScreen } from "./arrange";
import type { Watcher } from "./use-camera";
import type { PictureSource } from "./use-screen-picture";

/** Named places for later parts of the canvas. */
export type CanvasSlots = {
  /** Beside a screen's name. */
  besideName?: (id: string) => ReactNode;
  /** On a screen, in its own pixels. */
  marks?: (
    screen: Destination,
    /** Whether it is the open screen, and its live page. */
    open: { here: boolean; frame: HTMLIFrameElement | null },
  ) => ReactNode;
  /** Between screens, in canvas units: each part draws a layer of its own. */
  between?: readonly ((screens: PlacedScreen[]) => ReactNode)[];
  bottomCenter?: ReactNode;
  bottomLeft?: ReactNode;
  /** Over the canvas at the right, such as a `CanvasPanel`. */
  overRight?: ReactNode;
  /** Left of Play, for the screen the person is at. */
  beforePlay?: (at: string | null, closeOthers: () => void) => ReactNode;
  /** A panel for that screen; `taken` while another stands in its place. */
  overRightAt?: (at: string | null, taken: boolean) => ReactNode;
};

/** "unsupported" is the computer's word; "unavailable" is one screen's. */
export type PictureReport = "ready" | "unavailable" | "unsupported" | "none";

export type CanvasActions = {
  /** Absent for work that has no pictures yet. */
  pictures: PictureSource | null;
  slots: CanvasSlots;
  /** What screens of an imported canvas lack, by the screen's ID. */
  missing?: ReadonlyMap<string, DesignMissing> | undefined;
  report: (id: string, picture: PictureReport) => void;
  /** Says why pictures are not written to disk. */
  warn?: ((warning: string) => void) | undefined;
  open: (id: string) => void;
  /** Told of every move of the view and of its coming to rest. */
  watch?: ((watcher: Watcher) => () => void) | undefined;
  play?: ((id: string) => void) | undefined;
  /** Writing words on a live screen; absent where nothing is edited by hand. */
  words?: WordsBoard | undefined;
  /** Starts moving a screen by keyboard; absent where nothing is arranged. */
  move?: ((id: string) => void) | undefined;
  comment?:
    | {
        start: (id: string) => void;
        pick: (destination: Destination, target: Target) => void;
        /** Closes what is open over the screen; false when nothing was. */
        leave: () => boolean;
      }
    | undefined;
};

export const CanvasContext = createContext<CanvasActions | null>(null);
