import { useSyncExternalStore } from "react";
import type { StatusLineMessage } from "@/components/ui/use-status-line";
import type { TemplatePreview } from "./api";
import type { DialogRow } from "./choice";

export type Added = {
  id: string;
  /** The Project's name, or "Workspace". */
  where: string;
  project: string | null;
  /** The Workflows it made, whose Agents wait for a yes. */
  workflows: readonly string[];
  needs: TemplatePreview["needs"] | undefined;
  /** What was added, part by part, as the dialog said it. */
  rows: readonly DialogRow[];
  /** The ticket types a first ticket can be: the new ones and those you moved. */
  types: readonly string[];
  /** Your types that follow one of its Workflows now. */
  taken: readonly string[];
  /** Which workflows types follow in the Project, and everywhere else. */
  follows: string | null;
};

// The last template added from this window, so its page can still take it back
// after the status line has gone. Core refuses Undo once a part is used.
const added = new Map<string, Added>();
// The one whose page still has to show what is ready.
let fresh: string | null = null;

const pages = new Set<() => void>();
const subscribe = (page: () => void) => {
  pages.add(page);
  return () => void pages.delete(page);
};
const changed = () => pages.forEach((page) => page());

export const rememberAdded = (template: string, entry: Added) => {
  added.set(template, entry);
  fresh = template;
  changed();
};
/** What this window added from a template, until it is taken back anywhere. */
export const useAdded = (template: string) =>
  useSyncExternalStore(subscribe, () => added.get(template));
/** By the addition's own ID: the template may be known by another one now. */
export const forgetAdded = (addition: string) => {
  for (const [template, entry] of added)
    if (entry.id === addition) added.delete(template);
  changed();
};
/** An opened file that is kept gets a new ID; what was added stays with it. */
export const moveAdded = (from: string, to: string) => {
  const entry = added.get(from);
  if (!entry) return;
  added.delete(from);
  added.set(to, entry);
  changed();
};
export const isFresh = (template: string) => fresh === template;
export const seen = () => {
  fresh = null;
};

// The template another page asked Settings → Templates to open on.
let asked: string | null = null;
export const askForTemplate = (id: string) => {
  asked = id;
};
export const takeAskedTemplate = () => {
  const id = asked;
  asked = null;
  return id;
};

/** Said after Undo, with what core kept. */
export const tookBack = (
  name: string,
  notices: readonly string[] = [],
): StatusLineMessage =>
  notices.length
    ? { message: `Took back ${name}. ${notices.join(" ")}`, wrap: true }
    : { message: `Took back ${name}` };
