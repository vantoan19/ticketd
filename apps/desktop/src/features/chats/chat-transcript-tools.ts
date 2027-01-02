import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import { unified } from "unified";
import type {
  ItemOf,
  LinkedRecord,
  RecordChange,
  SubAgent,
  TranscriptItem,
} from "./client";
import { splitStepPath } from "./files";
import {
  failureMarkerMatches,
  goneWords,
  markerText,
  partsText,
  receiptLine,
  recordNamer,
  stepWords,
  stopMarkerText,
  type TranscriptPart,
  type TurnRow,
  changeLine,
} from "./model";
import { isContextInjectionStep } from "./stretch";
import {
  documentResultWords,
  linkedReceiptTicket,
  receiptLayout,
  ticketResultMetadata,
  ticketResultWords,
} from "./receipt-results";
import type { TranscriptDetail } from "./transcript-detail";

export type ChatSearchMatch = {
  anchor: string;
  occurrence: number;
  turn?: string;
  stretch?: string;
};

export const STEP_TOOL_SEARCH_PREFIX = "step-tool:";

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

export { isContextInjectionStep } from "./stretch";

/** Count visible tool steps in a turn while excluding internal context-injection rows. */
export function visibleStepCount(rows: readonly TurnRow[]): number {
  return rows.filter(
    (row) => row.kind === "step" && !isContextInjectionStep(row.step),
  ).length;
}

function recordText(change: RecordChange) {
  switch (change.kind) {
    case "status":
      return `Moved ${change.reference}${goneWords(change.gone)} to ${change.to_project_status?.name ?? change.to}`;
    case "update":
      return `Posted an update on ${change.reference}${goneWords(change.gone)}`;
    case "notes_added":
    case "notes_rewritten":
      return changeLine(change);
    case "document":
      return `Created the Document ${change.title}${goneWords(change.gone)}`;
  }
}

export type FindChatMatchesOptions = {
  density?: TranscriptDetail | undefined;
  inSubAgent?: boolean | undefined;
  ticketResultText?: ReadonlyMap<string, string>;
};

/** Loaded transcript order, including Steps and progress currently behind folds. */
export function findChatMatches(
  parts: readonly TranscriptPart[],
  query: string,
  links: LinkedRecord[],
  harness: string,
  options?: FindChatMatchesOptions,
): ChatSearchMatch[] {
  if (!query.trim()) return [];
  const density = options?.density ?? "standard";
  const inSubAgent = options?.inSubAgent ?? false;
  const pattern = searchPattern(query);
  const matches: ChatSearchMatch[] = [];
  const name = recordNamer(links);
  const add = (text: string, target: Omit<ChatSearchMatch, "occurrence">) => {
    Array.from(text.matchAll(pattern)).forEach((_match, occurrence) =>
      matches.push({ ...target, occurrence }),
    );
  };
  // Who wrote the Turn being searched; outside a Turn, the Chat's Harness.
  let writer = harness;
  const addWarnings = (
    items: readonly ItemOf<"marker">[],
    anchorKey: string,
    turn?: string,
    stretch?: string,
  ) => {
    if (!items.length) return;
    const context = {
      ...(turn !== undefined && { turn }),
      ...(stretch !== undefined && { stretch }),
    };
    const count = items.length;
    add(`${count} ${writer} ${count === 1 ? "warning" : "warnings"}`, {
      anchor: `warnings:${items[0]?.id ?? anchorKey}`,
      ...context,
    });
    for (const warning of items) {
      if (warning.message) {
        add(warning.message, { anchor: warning.id, ...context });
      }
    }
  };
  const rowMatches = (
    row: TurnRow,
    turn: string,
    stretch?: string,
    shownReceiptCounts?: Map<string, number>,
  ) => {
    const target = { anchor: row.key, turn, ...(stretch && { stretch }) };
    if (row.kind === "step") {
      if (density !== "verbose" && isContextInjectionStep(row.step)) return;
      const words = stepWords(row.step, name);
      const label = partsText(
        words.parts.map((part) => {
          if (!part.path) return part;
          const { folder, name } = splitStepPath(part.text);
          return { ...part, text: folder + name };
        }),
      );
      const before = matches.length;
      add(words.suffix ? `${label} · ${words.suffix.text}` : label, target);
      // A plain-language label can move the original tool name into the disclosure.
      if (
        matches.length === before &&
        row.step.kind === "other" &&
        row.step.description
      ) {
        add(row.step.target, {
          ...target,
          anchor: STEP_TOOL_SEARCH_PREFIX + row.key,
        });
      }
    }
    if (row.kind === "progress") add(replyText(row.item), target);
    if (row.kind === "note") add(markerText(row.item, writer, false), target);
    if (row.kind === "receipt") {
      add(receiptLine(row.item), {
        anchor: `receipt:${row.item.id}`,
        turn,
        ...(stretch && { stretch }),
      });
    }
    if (row.kind === "record") {
      const text = recordText(row.change);
      const remaining = shownReceiptCounts?.get(text) ?? 0;
      if (remaining > 0) {
        shownReceiptCounts?.set(text, remaining - 1);
        return;
      }
      add(text, {
        anchor: `record:${row.key}`,
        turn,
        ...(stretch && { stretch }),
      });
    }
    if (row.kind === "warnings") {
      addWarnings(row.items, row.key, turn, stretch);
    }
  };
  for (const part of parts) {
    writer = (part.kind === "turn" && part.turn.harness?.name) || harness;
    if (part.kind === "item") {
      const { item } = part;
      if (item.kind === "user") add(item.text, { anchor: item.id });
      if (item.kind === "response") add(replyText(item), { anchor: item.id });
      if (item.kind === "marker") {
        if (item.reason === "warning") addWarnings([item], item.id);
        else {
          add(stopMarkerText(item, writer, false, inSubAgent), {
            anchor: item.id,
          });
        }
      }
    } else if (part.kind === "turn") {
      const { turn } = part;
      const results = !turn.live
        ? receiptLayout(turn.changes, turn.key)
        : undefined;
      const inlineReceipts =
        results && !results.ticketRowsReplaceReceipt ? results.shown : [];
      const documents = (results?.documents ?? []).map(({ change, search }) => {
        const { title, detail } = documentResultWords(change);
        return { change, search, text: `${title} ${detail}` };
      });
      const tickets = (results?.ticketCards ?? []).map((card) => {
        const linked = linkedReceiptTicket(links, card.reference);
        const { reference, searchText } = ticketResultWords({
          ...card,
          ...ticketResultMetadata(card, linked),
        });
        return {
          reference,
          search: card.search,
          text:
            (card.search && options?.ticketResultText?.get(card.search)) ??
            searchText,
        };
      });

      const shownReceiptCounts = new Map<string, number>();
      const deduplicate = (change: RecordChange, shown: string) => {
        const history = recordText(change);
        const occurrences = [...shown.matchAll(pattern)].length;
        // Keep distinct historical phrases discoverable. Only skip the repeated match
        // when this result exposes the same number of hits for the current query.
        if (
          occurrences > 0 &&
          occurrences === [...history.matchAll(pattern)].length
        ) {
          shownReceiptCounts.set(
            history,
            (shownReceiptCounts.get(history) ?? 0) + 1,
          );
        }
      };
      for (const { change } of inlineReceipts)
        deduplicate(change, recordText(change));
      for (const { change, text } of documents) deduplicate(change, text);
      if (results?.ticketRowsReplaceReceipt) {
        for (const { change } of results.shown) {
          if (change.kind !== "status") continue;
          const card = tickets.find(
            ({ reference }) => reference === change.reference,
          );
          if (card) deduplicate(change, card.text);
        }
      }
      for (const block of turn.blocks) {
        if (block.kind === "stretch") {
          for (const row of block.rows)
            rowMatches(row, turn.key, block.key, shownReceiptCounts);
        } else rowMatches(block, turn.key, undefined, shownReceiptCounts);
      }
      if (turn.final) add(replyText(turn.final), { anchor: turn.final.id });
      if (turn.marker) {
        add(
          stopMarkerText(
            turn.marker,
            writer,
            failureMarkerMatches(turn.marker, turn.final?.text),
            inSubAgent,
          ),
          { anchor: turn.marker.id },
        );
      }
      for (const { change, search } of inlineReceipts) {
        if (search) add(recordText(change), { anchor: search });
      }
      for (const { search, text } of [...documents, ...tickets]) {
        if (search) add(text, { anchor: search });
      }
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
