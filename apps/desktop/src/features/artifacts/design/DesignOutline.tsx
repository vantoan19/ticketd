import { useState, type KeyboardEvent, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { SearchInput } from "@/components/ui/search-input";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { CommentCount } from "./CommentCount";
import { isLargeDesign, lanesOf, type Destination } from "./design-model";

/** Arrow keys, j and k, Home and End move among the outline's rows. */
function rove(event: KeyboardEvent<HTMLElement>) {
  if (event.target instanceof HTMLInputElement) return;
  const rows = [
    ...event.currentTarget.querySelectorAll<HTMLElement>("[data-row]"),
  ];
  const at = rows.indexOf(event.target as HTMLElement);
  if (at < 0) return;
  const next =
    event.key === "ArrowDown" || event.key === "j"
      ? at + 1
      : event.key === "ArrowUp" || event.key === "k"
        ? at - 1
        : event.key === "Home"
          ? 0
          : event.key === "End"
            ? rows.length - 1
            : undefined;
  if (next === undefined) return;
  event.preventDefault();
  rows[Math.max(0, Math.min(rows.length - 1, next))]?.focus();
}

function Row({
  icon,
  title,
  selected,
  end,
  onClick,
}: {
  icon?: ReactNode;
  title: string;
  selected?: boolean;
  end?: ReactNode;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className="design-row"
      data-row=""
      aria-current={selected || undefined}
      onClick={onClick}
    >
      {icon}
      <span className="design-row-title">{title}</span>
      {end}
    </button>
  );
}

const Commented = () => (
  <span className="design-row-comment">
    <DesktopIcon name="MessageSquare" size={14} />
    <span className="sr-only">, has comments</span>
  </span>
);

export function DesignOutline({
  design,
  destinations,
  selected,
  flow,
  commented,
  onChoose,
  onFlow,
  onHide,
}: {
  design: ArtifactDesign;
  destinations: Map<string, Destination>;
  selected: string;
  flow: string | null;
  /** How many open comments each destination has on this version. */
  commented: ReadonlyMap<string, number>;
  onChoose: (id: string) => void;
  onFlow: (id: string) => void;
  onHide: () => void;
}) {
  const hide = (
    <IconButton label="Hide outline" size="icon-compact" onClick={onHide}>
      <DesktopIcon name={isLargeDesign(design) ? "X" : "PanelLeftClose"} />
    </IconButton>
  );
  if (isLargeDesign(design))
    return (
      <LargeOutline
        design={design}
        destinations={destinations}
        selected={selected}
        flow={flow}
        commented={commented}
        onChoose={onChoose}
        hide={hide}
      />
    );
  const section = (kind: "screen" | "state") => {
    const items = [...destinations.values()].filter(
      (item) => item.kind === kind,
    );
    return items.map((item) => (
      <Row
        key={item.id}
        icon={
          <DesktopIcon
            name={kind === "screen" ? "Frame" : "Layers"}
            size={15}
          />
        }
        title={item.title}
        selected={item.id === selected}
        end={commented.has(item.id) && <Commented />}
        onClick={() => onChoose(item.id)}
      />
    ));
  };
  return (
    <nav
      className="design-outline"
      aria-label="Design outline"
      onKeyDown={rove}
    >
      <section>
        <header>
          <h3>Screens</h3>
          {hide}
        </header>
        {section("screen")}
      </section>
      {design.states.length > 0 && (
        <section>
          <header>
            <h3>States</h3>
          </header>
          {section("state")}
        </section>
      )}
      {design.flows.length > 0 && (
        <section>
          <header>
            <h3>Flows</h3>
          </header>
          {design.flows.map((item) => (
            <Row
              key={item.id}
              icon={<DesktopIcon name="Route" size={15} />}
              title={item.title}
              end={
                item.id === flow && (
                  <>
                    <DesktopIcon name="Check" size={15} />
                    <span className="sr-only">, shown</span>
                  </>
                )
              }
              onClick={() => onFlow(item.id)}
            />
          ))}
        </section>
      )}
    </nav>
  );
}

function LargeOutline({
  design,
  destinations,
  selected,
  flow,
  commented,
  onChoose,
  hide,
}: {
  design: ArtifactDesign;
  destinations: Map<string, Destination>;
  selected: string;
  flow: string | null;
  commented: ReadonlyMap<string, number>;
  onChoose: (id: string) => void;
  hide: ReactNode;
}) {
  const [query, setQuery] = useState("");
  const [opened, setOpened] = useState<Record<string, boolean>>({});
  const wanted = query.trim().toLocaleLowerCase();
  const lanes = lanesOf(design).map((lane) => ({
    ...lane,
    found: lane.steps.filter((id) =>
      destinations.get(id)?.title.toLocaleLowerCase().includes(wanted),
    ),
  }));
  const matching = wanted ? lanes.filter((lane) => lane.found.length) : lanes;
  return (
    <nav
      className="design-outline design-outline-large"
      aria-label="Design outline"
      onKeyDown={rove}
    >
      <div className="design-search">
        <SearchInput
          aria-label="Find a screen"
          placeholder="Find a screen"
          value={query}
          onValueChange={setQuery}
          variant="filled"
          fill
        />
        {hide}
      </div>
      {matching.map((lane) => {
        const open = wanted !== "" || (opened[lane.id] ?? lane.id === flow);
        return (
          <section key={lane.id}>
            <button
              type="button"
              className="design-row design-summary"
              data-row=""
              aria-expanded={open}
              onClick={() => setOpened({ ...opened, [lane.id]: !open })}
            >
              <DesktopIcon name="ChevronRight" size={14} />
              <span className="design-row-title">{lane.title}</span>
              <span className="design-count">{lane.steps.length}</span>
            </button>
            {open &&
              lane.found.map((id) => (
                <Row
                  key={id}
                  title={destinations.get(id)!.title}
                  selected={id === selected && lane.id === flow}
                  end={
                    commented.has(id) && (
                      <CommentCount count={commented.get(id)!} />
                    )
                  }
                  onClick={() => onChoose(id)}
                />
              ))}
          </section>
        );
      })}
      {matching.length === 0 && (
        <p className="design-no-match" role="status">
          No screen matches “{query.trim()}”.
        </p>
      )}
    </nav>
  );
}
