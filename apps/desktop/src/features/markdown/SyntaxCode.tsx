import { useMemo } from "react";
import {
  highlightedCode,
  useSyntaxHighlighting,
} from "./use-syntax-highlighting";

export function SyntaxCode({
  source,
  language,
}: {
  source: string;
  language: string;
}) {
  const lowlight = useSyntaxHighlighting(Boolean(language));
  const tokens = useMemo(
    () => highlightedCode(lowlight, language, source),
    [lowlight, source, language],
  );
  return <code>{tokens}</code>;
}
