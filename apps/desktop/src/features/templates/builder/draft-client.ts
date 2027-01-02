import { invoke } from "@/lib/api/bridge-failure";
import type { DraftSource } from "@/lib/api/bindings/DraftSource";
import { g, type Infer } from "@/lib/wire-guard";
import { read } from "@/lib/workspace-reads/catalog";
import { useRead } from "@/lib/workspace-reads/use-read";

export type { DraftSource };

const draftSchema = g.object({
  id: g.string(),
  revision: g.number().int(),
  file: g.string(),
  missing: g.array(g.object({ at: g.string(), what: g.string() })),
  /** The Chat that builds this draft. */
  chat_id: g.string().nullable(),
  /** The draft before the changes its Chat made and nobody decided on. */
  before: g.string().nullable(),
});
export type StoredDraft = Infer<typeof draftSchema>;

const savedSchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("saved"), draft: draftSchema }),
  g.object({ kind: g.literal("changed"), draft: draftSchema }),
]);

/**
 * The builder's commands. `save` is the only one a change to a draft sends;
 * the others make, list and delete drafts.
 */
export const draftsClient = {
  async list(): Promise<StoredDraft[]> {
    return g.array(draftSchema).parse(await invoke("template_drafts"));
  },
  async save(
    draft: { id: string; revision: number } | null,
    file: string,
    before: string | null = null,
  ): Promise<Infer<typeof savedSchema>> {
    return savedSchema.parse(
      await invoke("save_template_draft", {
        draft,
        file,
        // Left out, it says that nothing waits to be decided.
        ...(before !== null && { before }),
      }),
    );
  },
  /** Deletes a draft and answers what was removed, for `restore`. */
  async remove(id: string): Promise<StoredDraft | null> {
    return draftSchema
      .nullable()
      .parse(await invoke("delete_template_draft", { id }));
  },
  /** Puts a deleted draft back: the same one, with its Chat and undecided changes. */
  async restore(draft: StoredDraft | null): Promise<void> {
    if (draft) await invoke("restore_template_draft", { draft });
  },
  async source(source: DraftSource, name: string): Promise<string> {
    return g
      .string()
      .parse(await invoke("template_draft_source", { source, name }));
  },
};

const draftsRead = read({
  key: "template-drafts",
  call: draftsClient.list,
  failure: "load your drafts",
});

export function useDrafts() {
  return useRead(draftsRead, null);
}
