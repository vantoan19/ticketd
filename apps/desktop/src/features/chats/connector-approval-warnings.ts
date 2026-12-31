import type { Nodes } from "mdast";
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import { unified } from "unified";
import type { PendingRequest } from "./model";

export function isDeleteApproval(
  approval: PendingRequest["connector_approval"],
) {
  return approval?.irreversible || approval?.preview?.kind === "delete";
}

const parser = unified().use(remarkParse).use(remarkGfm);
const invisible = /[\p{Default_Ignorable_Code_Point}\u00a0\u2028\u2029]/gu;

export function showHiddenCharacters(exact: string): string {
  // JSON uses UTF-16 escapes, including surrogate pairs for characters above U+FFFF.
  return exact.replace(invisible, (character) =>
    character
      .split("")
      .map((unit) => `\\u${unit.charCodeAt(0).toString(16).padStart(4, "0")}`)
      .join(""),
  );
}

export function approvalWarnings(
  markdown: string,
  exact: string,
  place: string,
): string[] {
  const definitions = new Map<string, string>();
  const references: string[] = [];
  const destinations: string[] = [];
  let images = false;
  let html = false;
  let hidden = exact.search(invisible) !== -1 || place.search(invisible) !== -1;
  function walk(node: Nodes) {
    switch (node.type) {
      case "link":
        destinations.push(node.url);
        break;
      case "linkReference":
        references.push(node.identifier);
        break;
      case "definition":
        if (!definitions.has(node.identifier))
          definitions.set(node.identifier, node.url);
        break;
      case "image":
      case "imageReference":
        images = true;
        break;
      case "html":
        html = true;
        break;
      case "text":
        hidden ||= node.value.search(invisible) !== -1;
        break;
    }
    if ("children" in node) node.children.forEach(walk);
  }
  if (markdown) walk(parser.parse(markdown));
  for (const reference of references) {
    const destination = definitions.get(reference);
    if (destination !== undefined) destinations.push(destination);
  }

  const hosts = new Set<string>();
  let other = false;
  for (const destination of destinations) {
    try {
      const url = new URL(
        destination.startsWith("//") ? `https:${destination}` : destination,
      );
      if (url.protocol === "https:" || url.protocol === "http:") {
        hosts.add(url.host);
        continue;
      }
    } catch {
      // Relative destinations depend on the final location at the service.
    }
    other = true;
  }
  const visibleHosts = [...hosts].slice(0, 3).join(", ");
  const extra = hosts.size > 3 ? ` and ${hosts.size - 3} more` : "";
  return [
    // A long list of link destinations may need to scroll in a short window.
    ...(hidden
      ? ["Hidden characters can affect how this appears. Check Exact text."]
      : []),
    ...(hosts.size
      ? [
          `Links point to ${visibleHosts}${extra}. See Exact text for their addresses.`,
        ]
      : []),
    ...(other ? ["Some link destinations are only shown in Exact text."] : []),
    ...(images && html
      ? ["Images and embedded content are omitted from the preview."]
      : images
        ? ["Images are omitted from the preview."]
        : html
          ? ["Embedded content is omitted from the preview."]
          : []),
  ];
}
