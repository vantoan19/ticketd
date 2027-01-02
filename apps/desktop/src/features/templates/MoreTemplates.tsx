import { RouteArt } from "./RouteArt";
import type { Template } from "./template-file";

/** Three other templates under one template's page, its own kind of work first. */
export function MoreTemplates({
  of,
  templates,
  onOpen,
}: {
  of: Template;
  templates: readonly Template[];
  onOpen: (id: string) => void;
}) {
  const other = templates.filter(({ id }) => id !== of.id);
  const kind = (template: Template) =>
    template.data.category === of.data.category ? 0 : 1;
  const shown = [...other].sort((a, b) => kind(a) - kind(b)).slice(0, 3);
  if (!shown.length) return null;
  return (
    <section className="tpl-more" aria-label="More from ticketd">
      <h2>More from ticketd</h2>
      <ul>
        {shown.map((template) => (
          <li key={template.id}>
            <button type="button" onClick={() => onOpen(template.id)}>
              <span className="tpl-more-art">
                <RouteArt template={template} />
              </span>
              <span>
                <b>{template.data.name}</b>
                <small>{template.data.for}</small>
              </span>
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
