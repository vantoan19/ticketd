import { useEffect, useMemo, useState, type ReactNode } from "react";
import type { RootContent } from "hast";

type Lowlight = (typeof import("./syntax-highlighting"))["codeLowlight"];

/** Set once the highlighter has loaded, with the first code block read. */
let loaded: Lowlight | undefined;

export function useSyntaxHighlighting(enabled: boolean) {
  const [lowlight, setLowlight] = useState(loaded);
  useEffect(() => {
    if (!enabled || lowlight) return;
    let live = true;
    void import("./syntax-highlighting").then(({ codeLowlight }) => {
      loaded = codeLowlight;
      if (live) setLowlight(() => codeLowlight);
    });
    return () => {
      live = false;
    };
  }, [enabled, lowlight]);
  return lowlight;
}

export function highlightedCode(
  lowlight: Lowlight | undefined,
  language: string,
  source: string,
) {
  const tree = lowlight?.highlight(language, source);
  return tree?.children.length ? toReact(tree.children) : source;
}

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

/** The highlighter's tree is text in classed spans, rendered as React owns it. */
function toReact(nodes: RootContent[]): ReactNode[] {
  return nodes.map((node, index) =>
    node.type === "text" ? (
      node.value
    ) : node.type === "element" ? (
      <span
        key={index}
        className={[node.properties.className ?? []].flat().join(" ")}
      >
        {toReact(node.children)}
      </span>
    ) : null,
  );
}
