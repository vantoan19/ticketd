import { useState } from "react";
import { SearchInput } from "@/components/ui/search-input";
import { useCatalogLink } from "./use-catalog-link";
import { generated, type Report } from "./coverage-data";
import "./catalog.css";
import "./coverage.css";

const repo = "https://github.com/vantoan19/ticketd/blob/main/";

function coverageKey(text: string) {
  return text.toLowerCase().replace(/[\s-]+/g, "");
}

function coverageLabel(label: string) {
  return label.charAt(0).toUpperCase() + label.slice(1).replaceAll("-", " ");
}

export function Coverage({ report = generated }: { report?: Report }) {
  const link = useCatalogLink();
  const [query, setQuery] = useState("");
  const [review, setReview] = useState(false);
  if (!report)
    return (
      <p>
        Run <code>npm run coverage -w @ticketd/design-system</code> and restart
        Storybook to generate the inventory.
      </p>
    );
  const { rows, stories, errors, other } = report;
  const search = coverageKey(query);
  const shown = rows.filter(
    (row) =>
      (!review || row.review.length > 0) &&
      [
        row.section,
        row.label,
        ...row.parts,
        ...row.states.map((state) => state.name),
      ].some((value) => coverageKey(value).includes(search)),
  );
  const sections = [...new Set(shown.map((row) => row.section))];
  return (
    <main className="sb-unstyled catalog coverage">
      <small>Design System</small>
      <h1>Coverage</h1>
      <p>
        Inspect approved examples and their guidance. Linked tests show what to
        run. Check CI for results and review focus, reflow, contrast and motion
        in the rendered example.
      </p>
      <section aria-label="Catalog checks" className="coverage-checks">
        <div>
          <strong>{rows.length}</strong> entries
        </div>
        <div>
          <strong>{stories.filter((story) => story.approved).length}</strong> of{" "}
          <strong>{stories.length}</strong> stories approved as references
        </div>
        <div>
          <strong>{errors.length}</strong> blocking issues
        </div>
        <div>
          <strong>{rows.filter((row) => row.review.length).length}</strong> to
          review
        </div>
      </section>
      {errors.length > 0 && (
        <section>
          <h2>Broken references and missing coverage</h2>
          <ul>
            {errors.map((error) => (
              <li key={error}>{error}</li>
            ))}
          </ul>
        </section>
      )}
      <h2>Experimental, deprecated and other excluded stories</h2>
      {other.length ? (
        <ul>
          {other.map((entry) => (
            <li key={entry.id}>
              <a href={link("story/" + entry.id)} target="_parent">
                {entry.title} · {entry.name}
              </a>{" "}
              —{" "}
              {entry.tags
                .filter((tag) =>
                  [
                    "counterexample",
                    "experimental",
                    "deprecated",
                    "removed",
                    "draft",
                  ].includes(tag),
                )
                .join(", ")}
            </li>
          ))}
        </ul>
      ) : (
        <small>None in this index.</small>
      )}
      <h2>Inventory</h2>
      <div className="coverage-tools">
        <SearchInput
          fill
          aria-label="Search coverage"
          placeholder="Search entries, parts or states…"
          value={query}
          onValueChange={setQuery}
          count={shown.length}
        />
        <label>
          <input
            type="checkbox"
            checked={review}
            onChange={(event) => setReview(event.target.checked)}
          />{" "}
          Needs review
        </label>
      </div>
      <small role="status">
        {shown.length} of {rows.length} entries. States and accessibility cues
        apply to the linked family.
      </small>
      {sections.map((section) => (
        <section key={section}>
          <h2>
            {section} · {shown.filter((row) => row.section === section).length}
          </h2>
          {shown
            .filter((row) => row.section === section)
            .map((row) => (
              <article key={row.label}>
                <header>
                  <strong>{coverageLabel(row.label)}</strong>
                  {row.docs ? (
                    <a href={link("docs/" + row.docs)} target="_parent">
                      Guidance
                    </a>
                  ) : (
                    "Missing guidance"
                  )}
                  {row.source && (
                    <a
                      href={repo + row.source}
                      target="_blank"
                      rel="noreferrer"
                    >
                      Source
                    </a>
                  )}
                </header>
                <div>
                  <div className="coverage-wrap">
                    {row.states.map((state) => (
                      <a
                        key={state.id}
                        href={link("story/" + state.id)}
                        target="_parent"
                      >
                        {state.name}
                      </a>
                    ))}
                  </div>
                  {row.parts.length > 0 && (
                    <small>Parts · {row.parts.join(", ")}</small>
                  )}
                  <small>
                    {row.accessibility
                      ? "Accessibility cues in example"
                      : "Check accessibility guidance"}{" "}
                    · {row.id ? "Storybook test" : "No approved example"}
                  </small>
                  <div className="coverage-wrap">
                    {row.tests.map((path) => (
                      <a
                        key={path}
                        href={repo + path}
                        target="_blank"
                        rel="noreferrer"
                      >
                        {path.split("/").at(-1)}
                      </a>
                    ))}
                  </div>
                  {row.review.map((item) => (
                    <small className="coverage-note" key={item}>
                      {item}
                    </small>
                  ))}
                </div>
              </article>
            ))}
        </section>
      ))}
    </main>
  );
}
