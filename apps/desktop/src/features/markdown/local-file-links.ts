import { createContext } from "react";

export const LocalFileLinks = createContext<{
  check: (path: string) => Promise<boolean | "ask">;
  pathFromLink: (href: string) => string | null;
} | null>(null);
