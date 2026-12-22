import { previewMotionChanged } from "./preview-settings";
import { useEffect, useState } from "react";
import { ArrowUpRight, Plus, MoveLeft, MoveRight } from "lucide-react";
import { Button } from "@/components/ui/button";
import { SearchInput } from "@/components/ui/search-input";
import css from "@/styles.css?raw";
import { repo } from "./Catalog";
import "./tokens.css";

const groups = {
  Colors: "Use neutral surfaces for work and reserve color for meaning.",
  Type: "Use Geist for prose and Geist Mono for code. Ticket titles switch to the compact scale in panes up to 480px wide.",
  Sizing:
    "Use compact controls in headers and allow at least 44px for coarse pointers.",
  Elevation:
    "Use hairlines between neighbors and shadows to separate floating surfaces.",
  Icons:
    "Use 14px icons in compact and small buttons, 16px in regular controls. Pair icon-only actions with a name and tooltip.",
  Motion:
    "Compare the three springs. Reverse direction mid-flight to interrupt a transition. Reduced motion makes each change instant.",
};
type Group = keyof typeof groups;

function groupFor(name: string): Group {
  if (/^--(text-|font-)/.test(name)) return "Type";
  if (
    /^--(reading-|outline-|scrollbar-size|header-control-height|control-height|pane-header-height|target-coarse|scrim-blur)/.test(
      name,
    )
  )
    return "Sizing";
  if (
    /^--(shadow-|radius|focus-|border|hairline|spine|group-hairline|header-boundary|control-boundary)/.test(
      name,
    )
  )
    return "Elevation";
  if (name.startsWith("--icon-")) return "Icons";
  if (
    /^--(dur-|spring-|motion-|ease-|stagger|overlay-|dialog-scale)/.test(name)
  )
    return "Motion";
  return "Colors";
}

// Only the desktop token blocks precede the Tailwind aliases. Read values
// from the live root so aliases, dark overrides and reduced motion resolve.
const [tokenBlock] = css.split("@theme inline", 1);
// The legacy focus shadow remains in CSS for compatibility.
const names = [
  ...new Set(
    tokenBlock?.match(/^\s*--[\w-]+(?=\s*:)/gm)?.map((name) => name.trim()),
  ),
].filter((name) => name !== "--focus-ring");
const primaryRoles = [
  "--background",
  "--surface",
  "--foreground",
  "--muted-foreground",
  "--primary",
  "--accent",
  "--link-foreground",
  "--destructive",
  "--ring",
  "--interactive",
];

names.sort(
  (a, b) => Number(primaryRoles.includes(b)) - Number(primaryRoles.includes(a)),
);

function useValues() {
  const [values, setValues] = useState<Record<string, string>>({});
  useEffect(() => {
    const root = document.documentElement;
    function update() {
      const style = getComputedStyle(root);
      setValues(
        Object.fromEntries(
          names.map((name) => [name, style.getPropertyValue(name).trim()]),
        ),
      );
    }
    const observer = new MutationObserver(update);
    observer.observe(root, { attributeFilter: ["data-theme", "data-motion"] });
    const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    reduced?.addEventListener("change", update);
    document.addEventListener(previewMotionChanged, update);
    update();
    return () => {
      observer.disconnect();
      document.removeEventListener(previewMotionChanged, update);
      reduced?.removeEventListener("change", update);
    };
  }, []);
  return values;
}

function SpringDemo() {
  const [end, setEnd] = useState(false);
  return (
    <div className="token-springs">
      {["glide", "smooth", "travel"].map((spring) => (
        <div key={spring}>
          <span>{spring}</span>
          <div>
            <i
              style={{
                left: end ? "100%" : "0%",
                transition:
                  "left var(--spring-" +
                  spring +
                  "-t) var(--spring-" +
                  spring +
                  ")",
              }}
            />
          </div>
        </div>
      ))}
      <Button
        size="sm"
        variant="secondary"
        aria-pressed={end}
        onClick={() => setEnd(!end)}
      >
        Compare springs{" "}
        {end ? <MoveLeft aria-hidden /> : <MoveRight aria-hidden />}
      </Button>
    </div>
  );
}

function Sample({ name }: { name: string }) {
  const token = "var(" + name + ")";
  if (name.startsWith("--text-") && !/-(line|tracking)$/.test(name)) {
    const mono = name === "--text-code" || name === "--text-preview";
    return (
      <span
        aria-hidden
        style={{
          fontSize: token,
          lineHeight: "var(" + name + "-line, normal)",
          letterSpacing:
            name === "--text-ticket-title-compact"
              ? "var(--text-ticket-title-tracking)"
              : "var(" + name + "-tracking, normal)",
          fontFamily: mono ? "var(--font-mono)" : undefined,
          fontWeight: /title|section|heading/.test(name) ? 600 : 400,
        }}
      >
        {mono ? "T-142" : "Release notes"}
      </span>
    );
  }
  if (name.startsWith("--shadow-"))
    return <i aria-hidden style={{ boxShadow: token }} />;
  if (name.startsWith("--radius"))
    return (
      <i
        aria-hidden
        style={{ borderRadius: token, background: "var(--foreground)" }}
      />
    );
  if (groupFor(name) === "Sizing")
    return (
      <i
        aria-hidden
        style={{ width: token, height: 8, background: "var(--foreground)" }}
      />
    );
  if (
    groupFor(name) === "Colors" ||
    groupFor(name) === "Elevation" ||
    name === "--icon-positive" ||
    name === "--icon-caution"
  )
    return (
      <i
        aria-hidden
        style={{ background: token, boxShadow: "var(--shadow-border-base)" }}
      />
    );
  return null;
}

export function TokenBrowser() {
  const [group, setGroup] = useState<Group>("Colors");
  const [query, setQuery] = useState("");
  const values = useValues();
  const filter = query.trim().toLowerCase();
  const visible = names.filter((name) =>
    filter ? name.includes(filter) : groupFor(name) === group,
  );
  return (
    <main className="catalog token-browser">
      <small>Foundations</small>
      <h1>Token reference</h1>
      <p>Switch the toolbar theme to inspect live desktop values.</p>
      <div className="token-toolbar">
        <SearchInput
          aria-label="Search tokens"
          placeholder="Search all tokens…"
          fill
          value={query}
          onValueChange={setQuery}
          count={visible.length}
        />
        <a href={repo + "apps/desktop/src/styles.css"} target="_parent">
          Desktop source <ArrowUpRight aria-hidden />
        </a>
        <a href={repo + "docs/design/desktop-70-roles.csv"} target="_parent">
          Desktop 70 role mapping <ArrowUpRight aria-hidden />
        </a>
      </div>
      <div className="token-groups" role="group" aria-label="Token groups">
        {(Object.keys(groups) as Group[]).map((label) => {
          const active = !filter && label === group;
          return (
            <Button
              key={label}
              size="sm"
              variant={active ? "default" : "ghost"}
              aria-pressed={active}
              onClick={() => {
                setQuery("");
                setGroup(label);
              }}
            >
              {label}
            </Button>
          );
        })}
      </div>
      <h2 aria-live="polite">
        {filter
          ? visible.length
            ? "Search results"
            : "No matching tokens"
          : group}{" "}
        <small>{visible.length}</small>
      </h2>
      {!filter && (
        <>
          <div className="token-intro">{groups[group]}</div>
          {group === "Motion" && <SpringDemo />}
          {(group === "Sizing" || group === "Icons") && (
            <div className="catalog-demo">
              {(["compact", "sm", "default", "lg"] as const).map((size) => (
                <Button key={size} asChild size={size} variant="outline">
                  <span>
                    <Plus aria-hidden />
                    {size}
                  </span>
                </Button>
              ))}
            </div>
          )}
        </>
      )}
      <ul
        className={
          filter || group !== "Colors"
            ? "token-rows"
            : "token-rows token-colors"
        }
      >
        {visible.map((name) => {
          const value = values[name];
          return (
            <li key={name}>
              <Sample name={name} />
              <div>
                <code>{name}</code>
                {value && value.length > 40 ? (
                  <details>
                    <summary>Show value</summary>
                    <small>{value}</small>
                  </details>
                ) : (
                  <small>{value}</small>
                )}
              </div>
            </li>
          );
        })}
      </ul>
    </main>
  );
}
