import { useEffect, useRef, useState } from "react";
import { SearchInput } from "@/components/ui/search-input";
import { TooltipProvider } from "@/components/ui/tooltip";
import { generated } from "./coverage-data";
import { recommendations, type Entry } from "./find";

export function TaskSearch({ link }: { link: (path: string) => string }) {
  const [query, setQuery] = useState("");
  const first = useRef<HTMLAnchorElement>(null);
  return (
    <div className="catalog-search">
      <TooltipProvider>
        <SearchInput
          aria-label="Search approved examples"
          placeholder="Search approved examples…"
          value={query}
          fill
          onValueChange={setQuery}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === "ArrowDown" && first.current) {
              event.preventDefault();
              first.current.focus();
            }
            if (event.key === "Enter") first.current?.click();
          }}
        />
      </TooltipProvider>
      {query.trim() && <Results query={query} link={link} first={first} />}
    </div>
  );
}

function Results({
  query,
  link,
  first,
}: {
  query: string;
  link: (path: string) => string;
  first: React.RefObject<HTMLAnchorElement | null>;
}) {
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    void fetch("./index.json", { signal: controller.signal, cache: "no-store" })
      .then(async (response) => {
        if (!response.ok) throw new Error("Unavailable index");
        const index = await response.json();
        setEntries(Object.values(index.entries));
      })
      .catch(() => {
        if (!controller.signal.aborted) setFailed(true);
      });
    return () => controller.abort();
  }, []);
  if (failed)
    return (
      <small role="alert">Search unavailable. Clear the field to retry.</small>
    );
  if (!entries) return <small role="status">Loading examples…</small>;
  const matches = recommendations(entries, query, generated?.rows);
  return (
    <>
      <small role="status">
        {matches.length === 0
          ? "No approved match. Try a component name or a shorter task."
          : matches.length === 1
            ? "1 approved example"
            : matches.length + " approved examples"}
      </small>
      {matches.length > 0 && (
        <ul className="q-scroll">
          {matches.map(({ id, title, name, description }, index) => (
            <li key={id}>
              <a
                ref={index === 0 ? first : null}
                href={link("story/" + id)}
                target="_parent"
              >
                {title.replaceAll("/", " / ")} · {name}
                <small>{description}</small>
              </a>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
