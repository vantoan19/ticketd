import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { useStatusLine } from "@/components/ui/use-status-line";
import type { SettingsPageMeta } from "@/features/settings/settings-sections";
import { useIsMobile } from "@/hooks/use-mobile";
import type { Project } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { OpenTemplateDialog } from "./OpenTemplateDialog";
import { OpenedFrom, YoursRows } from "./YoursParts";
import { RouteArt } from "./RouteArt";
import { SaveTemplateDialog } from "./SaveTemplateDialog";
import { readTemplate, type Template } from "./template-file";
import { TemplatePreviewPage } from "./TemplatePreviewPage";
import { useShareTemplate } from "./use-share";
import { savedTemplate, useSavedTemplates, yoursClient } from "./yours-api";
import "./yours.css";

export const YOURS = "yours";

type Shown =
  | { kind: "saved"; template: Template }
  | { kind: "file"; name: string; template: Template };

/**
 * Your own templates on the Templates page: saving your setup, opening a file
 * somebody sent, and the ones you keep. `page` replaces the library while one
 * is open.
 */
export function useYours(
  projects: readonly Project[],
  meta: SettingsPageMeta,
  others: readonly Template[],
  onOpen: (id: string) => void,
  builder: {
    /** "Build your own", from nothing. */
    build: () => void;
    /** "Customize", on the page of one template. */
    customize: (template: Template) => ReactNode;
  },
  /** Two templates side by side, when there are two. */
  onCompare?: () => void,
) {
  const saved = useSavedTemplates();
  const [shown, setShown] = useState<Shown | null>(null);
  const [dialog, setDialog] = useState<"save" | "open" | null>(null);
  const share = useShareTemplate();
  const line = useStatusLine();
  const wrote = useWrote();
  const mobile = useIsMobile();

  async function keep(file: string) {
    const id = await yoursClient.keep(file);
    void wrote();
    return id;
  }

  async function keepOpened(file: string) {
    try {
      const id = await keep(file);
      setShown({ kind: "saved", template: savedTemplate(id, file) });
      line.show({ message: "Kept under Yours" });
    } catch (reason) {
      fail(reason, "keep the template");
    }
  }

  async function remove(template: Template) {
    try {
      await yoursClient.remove(template.id);
      setShown(null);
      void wrote();
      line.show({
        message: `Deleted ${template.data.name}`,
        undo: () => keep(template.file),
      });
    } catch (reason) {
      fail(reason, "delete the template");
    }
  }

  function fail(reason: unknown, doing: string) {
    const failure = describeFailure(reason, doing);
    line.show({
      message: `${failure.title}. ${failure.sentence}`,
      tone: "error",
      details: failure.details,
    });
  }

  const rows = (template: Template) => (
    <YoursRows
      onShare={() => void share(template.data.name, template.file)}
      onDelete={() => void remove(template)}
    />
  );

  let page: ReactNode = null;
  if (shown) {
    const { template } = shown;
    page = (
      <TemplatePreviewPage
        key={template.id}
        template={template}
        projects={projects}
        meta={meta}
        onBack={() => setShown(null)}
        others={others}
        onOpen={(id) => {
          setShown(null);
          onOpen(id);
        }}
        banner={(added) =>
          shown.kind === "file" && (
            <OpenedFrom
              name={shown.name}
              template={template}
              added={added}
              onKeep={() => void keepOpened(template.file)}
            />
          )
        }
        actions={
          <>
            {builder.customize(template)}
            {shown.kind === "saved" && (
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <IconButton
                    label={`More for ${template.data.name}`}
                    size="icon-compact"
                  >
                    <DesktopIcon name="Ellipsis" size="inherit" />
                  </IconButton>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  {rows(template)}
                </DropdownMenuContent>
              </DropdownMenu>
            )}
          </>
        }
      />
    );
  }

  // "Build your own" leads. Saving your whole setup is done rarely, so it waits
  // behind one quiet button, as everything else does in a narrow window.
  const openLabel = "Open a file…";
  const buildLabel = "Build your own";
  const more = (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton label="Your templates" size="icon-compact">
          <DesktopIcon name="Ellipsis" size="inherit" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {mobile && (
          <>
            {onCompare && (
              <DropdownMenuItem onSelect={onCompare}>Compare</DropdownMenuItem>
            )}
            <DropdownMenuItem onSelect={builder.build}>
              {buildLabel}
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => setDialog("open")}>
              {openLabel}
            </DropdownMenuItem>
          </>
        )}
        <DropdownMenuItem onSelect={() => setDialog("save")}>
          Save as template…
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
  const actions = mobile ? (
    more
  ) : (
    <>
      {more}
      {onCompare && (
        <Button
          type="button"
          variant="ghost"
          size="compact"
          onClick={onCompare}
        >
          Compare
        </Button>
      )}
      <Button
        type="button"
        variant="ghost"
        size="compact"
        onClick={() => setDialog("open")}
      >
        {openLabel}
      </Button>
      <Button
        type="button"
        variant="outline"
        size="compact"
        onClick={builder.build}
      >
        <DesktopIcon name="Plus" size={14} />
        {buildLabel}
      </Button>
    </>
  );

  const dialogs = (
    <>
      {dialog === "open" && (
        <OpenTemplateDialog
          onClose={() => setDialog(null)}
          onRead={(name, file) => {
            setDialog(null);
            setShown({
              kind: "file",
              name,
              template: { ...readTemplate(file), id: `file-${name}` },
            });
          }}
        />
      )}
      {dialog === "save" && (
        <SaveTemplateDialog
          projects={projects}
          onClose={() => setDialog(null)}
          onSaved={({ name, file }) => {
            setDialog(null);
            line.show({
              message: `Saved ${name} to Yours`,
              action: { label: "Share…", run: () => share(name, file) },
            });
          }}
        />
      )}
    </>
  );

  const templates = saved.value ?? [];

  /** The Yours shelf, for a category tab and what is searched. */
  const shelf = (category: string, words: string) => {
    const matching = templates.filter(
      ({ data }) =>
        !words ||
        `${data.name} ${data.for ?? ""}`.toLowerCase().includes(words),
    );
    if (category !== "All" && category !== YOURS) return null;
    if (saved.failure)
      return <FailureAlert failure={saved.failure} onRetry={saved.retry} />;
    if (!matching.length)
      return category === YOURS && saved.value ? (
        <p className="text-muted-foreground">
          {templates.length
            ? "No templates match."
            : "Templates you save or keep are here. They stay on this computer."}
        </p>
      ) : null;
    return (
      <section className="tpl-shelf" aria-label="Yours">
        <h2>Yours</h2>
        <div className="covers">
          {matching.map((template) => (
            <ContextMenuTarget
              key={template.id}
              label={`${template.data.name} actions`}
              ring="card"
              menu={() => rows(template)}
            >
              <button
                type="button"
                className="cover"
                onClick={() => setShown({ kind: "saved", template })}
              >
                <span className="cover-art">
                  <RouteArt template={template} />
                </span>
                <span className="cover-name">
                  <strong>{template.data.name}</strong>
                </span>
                {template.data.for && <small>{template.data.for}</small>}
              </button>
            </ContextMenuTarget>
          ))}
        </div>
      </section>
    );
  };

  return { page, actions, dialogs, shelf, count: templates.length };
}
