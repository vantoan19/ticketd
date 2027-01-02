import { createElement, useEffect, useState, type ReactNode } from "react";
import type { RootContent } from "hast";

type Lowlight = (typeof import("./syntax-highlighting"))["codeLowlight"];

/** Set once the highlighter has loaded, with the first code block or diff read. */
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
  renderText: (text: string) => ReactNode = (text) => text,
) {
  const tree = lowlight?.highlight(language, source);
  return tree?.children.length
    ? toReact(tree.children, renderText)
    : renderText(source);
}

/** The highlighter's tree is text in classed spans, rendered as React owns it. */
function toReact(
  nodes: RootContent[],
  renderText: (text: string) => ReactNode,
): ReactNode[] {
  return nodes.map((node, index) => {
    if (node.type === "text") return renderText(node.value);
    if (node.type !== "element") return null;
    return createElement(
      "span",
      {
        key: index,
        className: [node.properties.className ?? []].flat().join(" "),
      },
      toReact(node.children, renderText),
    );
  });
}
