import type { DesignMissing } from "@/lib/api/bindings/DesignMissing";
/** What every screen on the canvas may ask for. It stays the same while you move. */
import { createContext, type ReactNode } from "react";
import type { Target } from "../CommentSurface";
import type { Destination } from "../design-model";
import type { PlacedScreen } from "./arrange";
import type { PictureSource } from "./use-screen-picture";

/** Named places for later parts of the canvas. */
export type CanvasSlots = {
  /** Beside a screen's name. */
  besideName?: (id: string) => ReactNode;
  /** On a screen, in its own pixels. */
  marks?: (screen: Destination) => ReactNode;
  /** Between screens, in canvas units. */
  between?: (screens: PlacedScreen[]) => ReactNode;
  bottomCenter?: ReactNode;
  bottomLeft?: ReactNode;
  /** Over the canvas at the right, such as a `CanvasPanel`. */
  overRight?: ReactNode;
};

export type PictureReport = "ready" | "unavailable" | "none";

export type CanvasActions = {
  /** Absent for work that has no pictures yet. */
  pictures: PictureSource | null;
  slots: CanvasSlots;
  /** What screens of an imported canvas lack, by the screen's ID. */
  missing?: ReadonlyMap<string, DesignMissing> | undefined;
  report: (id: string, picture: PictureReport) => void;
  open: (id: string) => void;
  play?: ((id: string) => void) | undefined;
  comment?:
    | {
        start: (id: string) => void;
        pick: (destination: Destination, target: Target) => void;
        leave: () => void;
      }
    | undefined;
};

export const CanvasContext = createContext<CanvasActions | null>(null);
