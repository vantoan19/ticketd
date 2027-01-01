/** Beside the list of Artifacts a Design is only a picture: one click opens it. */
import { createContext } from "react";

export type PicturePane = {
  /** Opens the whole window at a screen, or at all screens. */
  open: (screen: string | null) => void;
};

export const PicturePaneContext = createContext<PicturePane | null>(null);
