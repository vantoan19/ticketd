import { createContext } from "react";

/** Inside a Markdown link, the image is passive and its actions sit beside the link. */
export const InlineImageLink = createContext<
  HTMLSpanElement | null | undefined
>(undefined);
