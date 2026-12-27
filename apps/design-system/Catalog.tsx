import {
  ArrowRight,
  Bot,
  Columns2,
  ListChecks,
  MousePointer2,
  PanelsTopLeft,
} from "lucide-react";
import { TaskSearch } from "./TaskSearch";
import { useCatalogLink } from "./use-catalog-link";
import { Button } from "@/components/ui/button";
import "./catalog.css";

export const repo = "https://github.com/vantoan19/ticketd/blob/main/";

export function PrimaryStoryLink() {
  const link = useCatalogLink();
  return (
    <a href={link("story/components-button--primary")} target="_parent">
      Button → Primary
    </a>
  );
}

export function Overview() {
  const link = useCatalogLink();

  const button = link("story/components-button--primary");
  const foundations = link(
    "story/foundations-token-reference--token-reference",
  );
  return (
    <main className="sb-unstyled catalog">
      <small>Overview</small>
      <h1>ticketd Design System</h1>
      <p>Explore the components and patterns behind ticketd.</p>
      <TaskSearch link={link} />
      <nav className="catalog-shortcuts" aria-label="Shortcuts">
        <a
          href={link("story/product-components-status--comparison")}
          target="_parent"
        >
          Product components
        </a>
        <a
          href={link("story/layout-patterns-navigation--application-shell")}
          target="_parent"
        >
          Layouts
        </a>
        <a
          href={link("story/scenario-patterns-human-and-ai-agent-work--start")}
          target="_parent"
        >
          Scenarios
        </a>
        <a
          href={link("story/scenario-patterns-compare--current-and-proposed")}
          target="_parent"
        >
          <Columns2 aria-hidden />
          Compare
        </a>
        <a href={link("docs/developing-with-ai--docs")} target="_parent">
          <Bot aria-hidden />
          AI review
        </a>
        <a href={link("docs/coverage--docs")} target="_parent">
          <ListChecks aria-hidden />
          Coverage
        </a>
      </nav>
      <nav className="catalog-grid" aria-label="Explore">
        <a href={foundations} target="_parent">
          <div aria-hidden="true" className="sample-type">
            Aa <i />
            <i />
            <i />
          </div>
          <span>
            Foundations <ArrowRight />
          </span>
        </a>
        <a href={link("docs/components-button--docs")} target="_parent">
          <div aria-hidden="true">
            <Button asChild variant="ghost" size="sm">
              <span>Cancel</span>
            </Button>
            <Button asChild size="sm">
              <span>Save changes</span>
            </Button>
          </div>
          <span>
            Components <ArrowRight />
          </span>
        </a>
        <a
          href={link("story/interaction-patterns-edit--recover")}
          target="_parent"
        >
          <div aria-hidden="true">
            <div className="sample-dialog">
              Edit report
              <i />
              <b />
            </div>
          </div>
          <span>
            Interaction patterns <ArrowRight />
          </span>
        </a>
        <a
          href={link("story/product-examples-tickets--filtered-list")}
          target="_parent"
        >
          <div aria-hidden="true">
            <div className="sample-record">
              <small>T-DS24 · Todo</small>
              Review release notes
              <i />
            </div>
          </div>
          <span>
            Product examples <ArrowRight />
          </span>
        </a>
      </nav>
      <h2>Get started</h2>
      <nav className="catalog-links" aria-label="Get started">
        <a href={button} target="_parent">
          <MousePointer2 />
          <span>
            Developers <small>Try a Button and inspect its props</small>
          </span>
          <ArrowRight />
        </a>
        <a href={foundations} target="_parent">
          <PanelsTopLeft />
          <span>
            Designers <small>Inspect tokens and motion across themes</small>
          </span>
          <ArrowRight />
        </a>
        <a href={link("docs/developing-with-ai--docs")} target="_parent">
          <Bot />
          <span>
            AI agents <small>Find the design rules for a UI change</small>
          </span>
          <ArrowRight />
        </a>
      </nav>
    </main>
  );
}

export function Foundations() {
  return (
    <main className="sb-unstyled catalog">
      <small>Foundations</small>
      <h1>Color and type</h1>
      <p>
        Keep the work in focus. Use quieter text for context and reserve color
        for meaning.
      </p>
      <h2>Color roles</h2>
      <p>Switch the toolbar theme to see how each role changes.</p>
      <ul className="catalog-colors">
        {[
          "background",
          "surface",
          "card",
          "foreground",
          "muted-foreground",
          "link-foreground",
          "primary",
          "ring",
          "destructive",
        ].map((role) => (
          <li key={role}>
            <i
              aria-hidden="true"
              style={{ backgroundColor: "var(--" + role + ")" }}
            />
            --{role}
          </li>
        ))}
      </ul>
      <h2>Typography</h2>
      <ul className="catalog-type">
        {[
          ["ticket-title", "Refresh invite links"],
          ["reading", "Review pending invitations before sending new links."],
          ["ui", "Save changes"],
          ["caption", "T-142 · Updated today"],
        ].map(([role, example]) => (
          <li key={role}>
            <small>--text-{role}</small>
            <span
              style={{
                fontSize: "var(--text-" + role + ")",
                lineHeight: "var(--text-" + role + "-line)",
              }}
            >
              {example}
            </span>
          </li>
        ))}
      </ul>
      <nav className="catalog-links" aria-label="References">
        <a href={repo + "apps/desktop/src/styles.css"} target="_parent">
          Desktop token source <ArrowRight />
        </a>
        <a href={repo + "docs/design/foundations.md"} target="_parent">
          Foundations guide <ArrowRight />
        </a>
      </nav>
    </main>
  );
}
