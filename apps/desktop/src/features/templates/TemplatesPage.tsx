import { useState, type ReactNode } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { SearchInput } from "@/components/ui/search-input";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { sectionMeta } from "@/features/settings/settings-sections";
import type { Project } from "@/lib/api/client";
import { takeAskedTemplate } from "./added";
import { useBuilder } from "./builder/useBuilder";
import { CompareDialog } from "./CompareDialog";
import { useTemplateLibrary } from "./api";
import { RouteArt } from "./RouteArt";
import { categoriesOf, type Template } from "./template-file";
import { TemplatePreviewPage } from "./TemplatePreviewPage";
import "./templates.css";
import { useYours, YOURS } from "./YoursLibrary";

const ALL = "All";

export function TemplatesPage({
  projects = [],
}: {
  projects?: readonly Project[];
}) {
  const library = useTemplateLibrary();
  const [open, setOpen] = useState(takeAskedTemplate);
  const [category, setCategory] = useState(ALL);
  const [search, setSearch] = useState("");
  const templates = library.value ?? [];
  const chosen = templates.find(({ id }) => id === open);
  const meta = sectionMeta("templates");
  const builder = useBuilder(projects);
  const [comparing, setComparing] = useState(false);
  const yours = useYours(
    projects,
    meta,
    templates,
    setOpen,
    builder,
    templates.length > 1 ? () => setComparing(true) : undefined,
  );

  if (builder.page) return builder.page;
  if (yours.page) return yours.page;
  if (chosen)
    return (
      <TemplatePreviewPage
        key={chosen.id}
        template={chosen}
        projects={projects}
        meta={meta}
        onBack={() => setOpen(null)}
        actions={builder.actions(chosen)}
        others={templates}
        onOpen={setOpen}
      />
    );

  const words = search.trim().toLowerCase();
  const shown = templates.filter(
    ({ data }) =>
      (category === ALL || data.category === category) &&
      (!words ||
        `${data.name} ${data.for ?? ""}`.toLowerCase().includes(words)),
  );

  return (
    <SettingsPage {...meta} endSlot={yours.actions}>
      <div className="tpl tpl-page">
        {library.failure && (
          <FailureAlert failure={library.failure} onRetry={library.retry} />
        )}
        <div className="tpl-tools">
          <div className="tpl-search">
            <SearchInput
              variant="filled"
              aria-label="Search templates"
              placeholder="Search templates…"
              value={search}
              onValueChange={setSearch}
            />
          </div>
          <div className="tpl-types">
            <SegmentedControl
              variant="section"
              aria-label="Show templates for"
              value={category}
              onValueChange={setCategory}
              options={[
                { value: ALL, label: ALL },
                ...categoriesOf(templates),
                { value: YOURS, label: "Yours" },
              ]}
            />
          </div>
        </div>
        {(category === ALL || category === YOURS) && !words && builder.shelf}
        {yours.shelf(category, words)}
        {yours.count > 0 && category === ALL && shown.length > 0 && (
          <h2 className="tpl-shelf-title">From ticketd</h2>
        )}
        <Covers
          templates={shown}
          onOpen={setOpen}
          last={!words && category === ALL && builder.tile}
        />
        {yours.dialogs}
        {comparing && (
          <CompareDialog
            templates={templates}
            onClose={() => setComparing(false)}
            onOpen={(id) => {
              setComparing(false);
              setOpen(id);
            }}
          />
        )}
        {library.value &&
          category !== YOURS &&
          !shown.length &&
          !yours.count && (
            <p className="text-muted-foreground">
              {templates.length
                ? "No templates match."
                : "This version of ticketd has no templates yet."}
            </p>
          )}
      </div>
    </SettingsPage>
  );
}

function Covers({
  templates,
  onOpen,
  last,
}: {
  templates: readonly Template[];
  onOpen: (id: string) => void;
  /** The tile that ends the library. */
  last?: ReactNode;
}) {
  return (
    <div className="covers">
      {templates.map((template) => (
        <button
          type="button"
          key={template.id}
          className="cover"
          onClick={() => onOpen(template.id)}
        >
          <span className="cover-art">
            <RouteArt template={template} />
          </span>
          <span className="cover-name">
            <strong>{template.data.name}</strong>
          </span>
          {template.data.for && <small>{template.data.for}</small>}
        </button>
      ))}
      {last}
    </div>
  );
}
