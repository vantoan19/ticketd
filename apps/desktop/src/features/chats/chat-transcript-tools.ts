import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import { unified } from "unified";
import type { ItemOf, LinkedRecord, SubAgent, TranscriptItem } from "./client";
import { splitStepPath } from "./files";
import {
  markerText,
  partsText,
  recordNamer,
  stepWords,
  type TranscriptPart,
  type TurnRow,
} from "./model";

export type ChatSearchMatch = {
  anchor: string;
  occurrence: number;
  turn?: string;
  stretch?: string;
};

const markdown = unified().use(remarkParse).use(remarkGfm);
const responseText = new WeakMap<ItemOf<"response">, string>();
const blockTypes = new Set([
  "root",
  "blockquote",
  "list",
  "listItem",
  "table",
  "tableRow",
]);

type MarkdownNode = { type: string; value?: string; children?: MarkdownNode[] };
function textOf(node: MarkdownNode): string {
  if (node.type === "break") return " ";
  return node.children
    ? node.children.map(textOf).join(blockTypes.has(node.type) ? "\n" : "")
    : (node.value ?? "");
}

function replyText(item: ItemOf<"response">) {
  const cached = responseText.get(item);
  if (cached !== undefined) return cached;
  const text = textOf(markdown.parse(item.text));
  responseText.set(item, text);
  return text;
}

function searchPattern(query: string) {
  return new RegExp(
    query
      .trim()
      .replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
      .replace(/\s+/g, "\\s+"),
    "giu",
  );
}

/** Loaded transcript order, including Steps and progress currently behind folds. */
export function findChatMatches(
  parts: readonly TranscriptPart[],
  query: string,
  links: LinkedRecord[],
  harness: string,
): ChatSearchMatch[] {
  if (!query.trim()) return [];
  const pattern = searchPattern(query);
  const matches: ChatSearchMatch[] = [];
  const name = recordNamer(links);
  const add = (text: string, target: Omit<ChatSearchMatch, "occurrence">) => {
    Array.from(text.matchAll(pattern)).forEach((_match, occurrence) =>
      matches.push({ ...target, occurrence }),
    );
  };
  const rowMatches = (row: TurnRow, turn: string, stretch?: string) => {
    const target = { anchor: row.key, turn, ...(stretch && { stretch }) };
    if (row.kind === "step") {
      const words = stepWords(row.step, name);
      const label = partsText(
        words.parts.map((part) => {
          if (!part.path) return part;
          const { folder, name } = splitStepPath(part.text);
          return { ...part, text: folder + name };
        }),
      );
      add(words.suffix ? `${label} · ${words.suffix.text}` : label, target);
    }
    if (row.kind === "progress") add(replyText(row.item), target);
    if (row.kind === "note") add(markerText(row.item, harness, false), target);
  };
  for (const part of parts) {
    if (part.kind === "item") {
      const { item } = part;
      if (item.kind === "user") add(item.text, { anchor: item.id });
      if (item.kind === "response") add(replyText(item), { anchor: item.id });
      if (item.kind === "marker" && item.reason === "note")
        add(markerText(item, harness, false), { anchor: item.id });
    } else if (part.kind === "turn") {
      const { turn } = part;
      for (const block of turn.blocks) {
        if (block.kind === "stretch") {
          for (const row of block.rows) rowMatches(row, turn.key, block.key);
        } else rowMatches(block, turn.key);
      }
      if (turn.final) add(replyText(turn.final), { anchor: turn.final.id });
    }
  }
  return matches;
}

export function moveMatch(index: number, by: number, count: number) {
  return count ? (index + by + count) % count : 0;
}

/** Find in rendered text without replacing React's nodes, links or code spans. */
export function chatMatchRanges(element: HTMLElement, query: string) {
  if (!query.trim()) return [];
  const nodes: { node: Text; start: number; end: number }[] = [];
  const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) =>
      node.parentElement?.closest(
        ".sr-only, [hidden], [aria-hidden=true]:not([data-chat-search-text])",
      )
        ? NodeFilter.FILTER_REJECT
        : NodeFilter.FILTER_ACCEPT,
  });
  let text = "";
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (!(node instanceof Text) || !node.length) continue;
    const start = text.length;
    text += node.data;
    nodes.push({ node, start, end: text.length });
  }
  return Array.from(text.matchAll(searchPattern(query)), (match) => {
    const start = match.index;
    const end = start + match[0].length;
    const first = nodes.find((node) => node.end > start);
    const last = nodes.find((node) => node.end >= end);
    const range = document.createRange();
    if (first && last) {
      range.setStart(first.node, start - first.start);
      range.setEnd(last.node, end - last.start);
    }
    return range;
  });
}

export type OutlineAgent = { id: string; anchor: string; label: string };
export type OutlineTurn = {
  id: string;
  anchor: string;
  label: string;
  agents: OutlineAgent[];
};

/** A steer splits the display into segments while the Turn itself continues. */
export function turnOutline(
  parts: readonly TranscriptPart[],
  items: readonly TranscriptItem[],
  agents: readonly SubAgent[],
): OutlineTurn[] {
  const turnIds = new Map(items.map((item) => [item.id, item.turn_id]));
  const agentNames = new Map(agents.map((agent) => [agent.id, agent.title]));
  const outline = new Map<string, OutlineTurn>();
  let prompt: ItemOf<"user"> | undefined;
  let lastId: string | undefined;
  let started: Extract<TranscriptPart, { kind: "started" }> | undefined;
  for (const part of parts) {
    if (part.kind === "item" && part.item.kind === "user") {
      prompt = part.item;
      started = undefined;
    } else if (part.kind === "started") {
      prompt = undefined;
      started = part;
    } else if (part.kind === "turn") {
      const { turn } = part;
      const id =
        turn.ids.map((key) => turnIds.get(key)).find(Boolean) ??
        prompt?.turn_id ??
        (prompt?.steer ? lastId : undefined) ??
        turn.key;
      const label =
        prompt?.text.trim().split("\n", 1)[0] ||
        (started ? "Resumed Chat" : `Turn ${outline.size + 1}`);
      const entry = outline.get(id) ?? {
        id,
        anchor: prompt?.id ?? started?.key ?? turn.key,
        label,
        agents: [],
      };
      for (const row of turn.rows) {
        if (row.kind !== "sub_agent") continue;
        const { sub_agent: agent } = row.item;
        entry.agents.push({
          id: agent,
          anchor: row.key,
          label: agentNames.get(agent) ?? "Sub-agent",
        });
      }
      outline.set(id, entry);
      lastId = id;
      started = undefined;
      prompt = undefined;
    }
  }
  return [...outline.values()];
}
