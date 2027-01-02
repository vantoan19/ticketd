import { useContext, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PaneHeader } from "@/components/ui/list-header";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { useIsMobile } from "@/hooks/use-mobile";
import type { Project } from "@/lib/api/client";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { askForTemplate } from "./added";
import { useTemplateLibrary } from "./api";
import { RouteArt } from "./RouteArt";
import { categoriesOf } from "./template-file";
import { TemplateStage } from "./TemplateStage";
import { UseDialog } from "./UseDialog";
import "./templates.css";

/**
 * What an empty Workspace offers first: up to four templates, by kind of work
 * when there are more.
 * `guide` is today's first-run guide, for a person who starts without one, and
 * while there is nothing to offer.
 */
export function StartPage({
  projects,
  guide,
}: {
  projects: readonly Project[];
  guide: ReactNode;
}) {
  const isMobile = useIsMobile();
  const library = useTemplateLibrary();
  const setup = useWorkflowSetup();
  const settings = useContext(SettingsNavigation);
  const [skipped, setSkipped] = useState(false);
  const [chosen, setCategory] = useState("");
  const [picked, setPicked] = useState<string | null>(null);
  const [using, setUsing] = useState(false);
  const templates = library.value ?? [];
  // Four fit in one row, so a library that small needs no kinds of work.
  const categories = templates.length > 4 ? categoriesOf(templates) : [];
  const category = chosen || categories[0]?.value;
  const picks = templates
    .filter(({ data }) => !category || data.category === category)
    .slice(0, 4);
  const template = picks.find(({ id }) => id === picked) ?? picks[0];
  // A Workspace that already has ticket types has been set up.
  if (skipped || !templates.length || setup.value?.ticket_types.length !== 0)
    return guide;

  const browse = (id?: string) => {
    if (id) askForTemplate(id);
    settings?.("templates");
  };

  return (
    <div className="first-run-host start-page tpl" data-own-entrance="">
      <PaneHeader
        title="All tickets"
        actions={
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={() => setSkipped(true)}
          >
            {isMobile ? "Skip" : "Start without a template"}
            <DesktopIcon name="ArrowRight" data-icon="inline-end" />
          </Button>
        }
      />
      <div
        className="start-scroll q-scroll"
        role="region"
        aria-label="Templates"
      >
        <div className="start-body">
          <header className="start-head">
            <div>
              <h2>What kind of work do you do?</h2>
              <p>
                Choose a template and try an example ticket. You can change the
                setup before you use it.
              </p>
            </div>
            <Button
              type="button"
              variant="outline"
              size="compact"
              onClick={() => browse()}
            >
              <DesktopIcon name="LayoutGrid" data-icon="inline-start" />
              All {templates.length} templates
            </Button>
          </header>
          {categories.length > 0 && (
            <div className="tpl-types">
              <SegmentedControl
                variant="section"
                aria-label="Kind of work"
                value={category!}
                onValueChange={setCategory}
                options={categories}
              />
            </div>
          )}
          <div className="start-picks" role="radiogroup" aria-label="Templates">
            {picks.map((entry) => (
              <button
                key={entry.id}
                type="button"
                role="radio"
                aria-checked={entry === template}
                data-state={entry === template ? "checked" : "unchecked"}
                className="start-pick"
                onClick={() => setPicked(entry.id)}
              >
                <RouteArt template={entry} />
                <span>{entry.data.name}</span>
              </button>
            ))}
          </div>
          {template && (
            <section className="start-show" aria-label={template.data.name}>
              <TemplateStage
                key={template.id}
                template={template}
                type={template.data.types[0]?.name}
              />
              <footer>
                <div>
                  <h3>{template.data.name}</h3>
                  <p>{template.data.for}</p>
                </div>
                <Button
                  type="button"
                  variant="outline"
                  size="compact"
                  onClick={() => browse(template.id)}
                >
                  See what’s inside
                </Button>
                <Button
                  type="button"
                  size="compact"
                  onClick={() => setUsing(true)}
                >
                  Use this template
                </Button>
              </footer>
            </section>
          )}
          <p className="start-foot">
            No Project needed. The example stays here, and no Agent starts.
          </p>
        </div>
      </div>
      {using && template && (
        <UseDialog
          template={template}
          without={[]}
          projects={projects}
          onClose={() => setUsing(false)}
          onAdded={() => {
            setSkipped(true);
            // Its page says what is ready, and asks to let the Agents start.
            browse(template.id);
          }}
        />
      )}
    </div>
  );
}
