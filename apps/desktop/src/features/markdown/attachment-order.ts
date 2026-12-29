import type { ExtraProps } from "react-markdown";
import type { Nodes } from "mdast";
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import { unified } from "unified";

type HastNode = {
  type: string;
  tagName?: string;
  properties?: Record<string, unknown>;
  children?: HastNode[];
};

/** One file a document links or shows, with the element that does. */
export type PlaceMention = { uri: string; node: ExtraProps["node"] };
/** Filled each time the document is rendered; read when a viewer opens. */
export type PlaceMentions = { current: PlaceMention[] };

export const ATTACHMENT_LINK_PREFIX = "ticketd://attachment/";

/**
 * A rehype plugin that records the attachments a document links or shows (a
 * card, a link in a sentence, a picture) in reading order, once per address:
 * the files Previous and Next walk. It changes nothing in the tree.
 */
export function attachmentOrder(into: PlaceMentions) {
  return (tree: HastNode) => {
    const found: PlaceMention[] = [];
    const seen = new Set<string>();
    const walk = (node: HastNode) => {
      if (node.type === "element") {
        const address =
          node.tagName === "a"
            ? node.properties?.href
            : node.tagName === "img"
              ? node.properties?.src
              : undefined;
        if (
          typeof address === "string" &&
          address.startsWith(ATTACHMENT_LINK_PREFIX) &&
          !seen.has(address)
        ) {
          seen.add(address);
          found.push({ uri: address, node: node as ExtraProps["node"] });
        }
      }
      node.children?.forEach(walk);
    };
    walk(tree);
    into.current = found;
  };
}

const markdown = unified().use(remarkParse).use(remarkGfm);

type FileDestination = { url: string; label: string; image: boolean };

/** The Markdown links and images that can be opened as files, including reference uses. */
export function markdownFileDestinations(source: string): FileDestination[] {
  if (!source.includes("![") && !source.includes(ATTACHMENT_LINK_PREFIX)) {
    return [];
  }
  const definitions = new Map<string, string>();
  const mentions: (FileDestination & { reference?: string })[] = [];
  const text = (node: Nodes): string => {
    if (node.type === "text" || node.type === "inlineCode") return node.value;
    if (node.type === "image" || node.type === "imageReference")
      return node.alt ?? "";
    return "children" in node ? node.children.map(text).join("") : "";
  };
  const walk = (node: Nodes) => {
    switch (node.type) {
      case "definition":
        if (!definitions.has(node.identifier))
          definitions.set(node.identifier, node.url);
        break;
      case "link":
      case "image":
        mentions.push({
          url: node.url,
          label: text(node),
          image: node.type === "image",
        });
        break;
      case "linkReference":
      case "imageReference":
        mentions.push({
          url: "",
          reference: node.identifier,
          label: text(node),
          image: node.type === "imageReference",
        });
        break;
    }
    if ("children" in node) node.children.forEach(walk);
  };
  walk(markdown.parse(source));
  return mentions.flatMap(({ url, reference, label, image }) => {
    const destination =
      reference === undefined ? url : definitions.get(reference);
    return destination &&
      (image || destination.startsWith(ATTACHMENT_LINK_PREFIX))
      ? [
          {
            url: destination,
            label: label === destination ? "" : label.trim(),
            image,
          },
        ]
      : [];
  });
}
