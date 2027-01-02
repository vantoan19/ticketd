// The last template added from this window, so its page can still take it back
// after the status line has gone. Core refuses Undo once a part is used.
import type { TemplatePreview } from "./api";

export type Added = {
  id: string;
  where: string;
  /** The Workflows it made, whose Agents wait for a yes. */
  workflows?: readonly string[] | undefined;
  needs?: TemplatePreview["needs"] | undefined;
};

const added = new Map<string, Added>();

export const rememberAdded = (template: string, entry: Added) =>
  added.set(template, entry);
export const recallAdded = (template: string) => added.get(template);
export const forgetAdded = (template: string) => added.delete(template);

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
