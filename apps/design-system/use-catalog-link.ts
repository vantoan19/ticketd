import { useContext } from "react";
import { CatalogTheme, CatalogThemePreference } from "./theme";

export function useCatalogLink() {
  const current = useContext(CatalogTheme);
  const preference = useContext(CatalogThemePreference);
  return (path: string) =>
    `./?path=/${path}&globals=theme:${preference ?? current}`;
}
