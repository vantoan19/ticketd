import type { Position } from "unist";

type MdNode = {
  type: string;
  value?: string;
  children?: MdNode[];
  position?: Position;
};

/**
 * Raw HTML is never rendered, but it is not dropped either: `<tag>` written in a brief
 * or Document reads as the literal text the person typed.
 */
export function htmlAsText() {
  const walk = (parent: MdNode) => {
    if (!parent.children) return;
    parent.children = parent.children.map((child) => {
      if (child.type !== "html") {
        walk(child);
        return child;
      }
      const text: MdNode = { type: "text", value: child.value ?? "" };
      return parent.type === "paragraph" ||
        parent.type === "heading" ||
        parent.type === "tableCell"
        ? text
        : {
            type: "paragraph",
            children: [text],
            ...(child.position && { position: child.position }),
          };
    });
  };
  return (tree: MdNode) => walk(tree);
}
