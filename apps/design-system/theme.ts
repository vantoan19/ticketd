import { createContext } from "react";

export const CatalogTheme = createContext<"light" | "dark">("light");

// Preserve the selected mode in links even when the system currently resolves to light or dark.
export const CatalogThemePreference = createContext<
  "light" | "dark" | "system" | null
>(null);
