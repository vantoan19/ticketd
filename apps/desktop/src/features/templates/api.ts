import { invoke } from "@/lib/api/bridge-failure";
import { setupPreviewSchema } from "@/lib/api/ticket-types";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import type { TemplateApply as WireApply } from "@/lib/api/bindings/TemplateApply";
import type { TemplateChoice as WireChoice } from "@/lib/api/bindings/TemplateChoice";
import type { TemplatePart } from "@/lib/api/bindings/TemplatePart";
import type { TemplatePreview as WirePreview } from "@/lib/api/bindings/TemplatePreview";
import type { TemplateUndone as WireUndone } from "@/lib/api/bindings/TemplateUndone";
import { g } from "@/lib/wire-guard";
import { read } from "@/lib/workspace-reads/catalog";
import { useRead } from "@/lib/workspace-reads/use-read";
import { readTemplate, type Template } from "./template-file";

export type { TemplatePart };
export type TemplateChoice = WireChoice;

const part = g.enum([
  "types",
  "workflows",
  "fields",
  "tags",
  "instructions",
  "agents",
  "examples",
]);

const entry = g.object({
  part,
  name: g.string(),
  detail: g.unknown(),
});

const previewSchema = g.object({
  name: g.string(),
  basis: g.string(),
  project: g.string().nullable(),
  added: g.array(entry),
  existing: g.array(entry),
  unavailable: g.array(entry),
  conflicts: g.array(entry),
  omitted: g.array(part),
  notices: g.array(g.string()).optional(),
  setup: setupPreviewSchema.nullable(),
  examples: g.array(g.unknown()),
});
export type TemplatePreview = ValidatedWire<typeof previewSchema, WirePreview>;

const applySchema = g.discriminatedUnion("kind", [
  g.object({
    kind: g.literal("applied"),
    id: g.string().nullable(),
    message: g.string().optional(),
    preview: previewSchema,
  }),
  previewSchema.extend({ kind: g.literal("review") }),
]);
export type TemplateApply = ValidatedWire<typeof applySchema, WireApply>;

const undoneSchema = g.object({
  undone: g.string(),
  notices: g.array(g.string()).optional(),
});

export const templatesClient = {
  async library(): Promise<Template[]> {
    return g
      .array(g.string())
      .parse(await invoke("template_library"))
      .map(readTemplate);
  },
  async preview(
    file: string,
    choice: TemplateChoice,
  ): Promise<TemplatePreview> {
    return previewSchema.parse(
      await invoke("preview_template", { file, choice }),
    );
  },
  async use(
    requestId: string,
    file: string,
    choice: TemplateChoice,
    basis: string,
  ): Promise<TemplateApply> {
    return applySchema.parse(
      await invoke("use_template", { requestId, file, choice, basis }),
    );
  },
  async undo(
    requestId: string,
    used: string,
  ): Promise<ValidatedWire<typeof undoneSchema, WireUndone>> {
    return undoneSchema.parse(
      await invoke("undo_template", { requestId, used }),
    );
  },
};

const libraryRead = read({
  key: "template-library",
  call: templatesClient.library,
  failure: "load the templates",
});

export function useTemplateLibrary(active = true) {
  return useRead(libraryRead, null, { active });
}
