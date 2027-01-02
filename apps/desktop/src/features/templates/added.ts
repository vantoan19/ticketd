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

export const rememberAdded = (template: string, entry: Added) => {
  added.set(template, entry);
  fresh = template;
};
export const recallAdded = (template: string) => added.get(template);
export const forgetAdded = (template: string) => added.delete(template);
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
