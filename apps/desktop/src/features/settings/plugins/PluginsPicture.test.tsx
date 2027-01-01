// @vitest-environment jsdom
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ConnectorLogosContext } from "./connector-logos";
import { ConnectorMark, LogoMark } from "./PluginsPicture";

const theme = vi.hoisted(() => ({ dark: false }));
vi.mock(import("@/lib/preferences"), async (load) => ({
  ...(await load()),
  useDarkTheme: () => theme.dark,
}));

afterEach(() => {
  cleanup();
  theme.dark = false;
});

const logo = {
  light: "data:image/svg+xml;base64,TElHSFQ=",
  dark: "data:image/svg+xml;base64,REFSSw==",
};
const fallback = <span data-testid="fallback" />;
const drawn = (view: ReturnType<typeof render>) =>
  view.container.querySelector("svg > image");

test("a logo is drawn only as an image inside an svg, hidden from screen readers", () => {
  const view = render(<LogoMark logo={logo} fallback={fallback} />);
  const image = drawn(view)!;
  expect(image.getAttribute("href")).toBe(logo.light);
  expect(image.closest("svg")?.getAttribute("aria-hidden")).toBe("true");
  expect(view.container.querySelector("img, object, iframe")).toBeNull();
  expect(view.queryByTestId("fallback")).toBeNull();
});

test("the dark logo is used in the dark theme, the normal one when there is none", () => {
  theme.dark = true;
  expect(
    drawn(render(<LogoMark logo={logo} fallback={fallback} />))?.getAttribute(
      "href",
    ),
  ).toBe(logo.dark);
  cleanup();
  expect(
    drawn(
      render(<LogoMark logo={{ ...logo, dark: null }} fallback={fallback} />),
    )?.getAttribute("href"),
  ).toBe(logo.light);
});

test("without a logo, or when it will not load, the icon the plugin has today stays", () => {
  const none = render(<LogoMark logo={undefined} fallback={fallback} />);
  expect(none.getByTestId("fallback")).toBeTruthy();
  cleanup();
  const view = render(<LogoMark logo={logo} fallback={fallback} />);
  fireEvent.error(drawn(view)!);
  expect(view.getByTestId("fallback")).toBeTruthy();
  expect(drawn(view)).toBeNull();
});

test("a size given to the mark is the size it is drawn at", () => {
  const view = render(<LogoMark logo={logo} fallback={fallback} size={14} />);
  const svg = view.container.querySelector("svg")!;
  expect(svg.style.width).toBe("14px");
  expect(svg.style.height).toBe("14px");
});

test("a connector takes its logo from the plugin, and only a plugin connector does", () => {
  const known = new Map([
    ["plugin:harbor:crm", logo],
    ["linear", logo],
  ]);
  const mark = (id: string, own?: typeof logo | null) =>
    render(
      <ConnectorLogosContext value={known}>
        <ConnectorMark id={id} {...(own !== undefined && { logo: own })} />
      </ConnectorLogosContext>,
    );
  expect(drawn(mark("plugin:harbor:crm"))?.getAttribute("href")).toBe(
    logo.light,
  );
  cleanup();
  // A built-in keeps its own mark, whatever the lookup says.
  expect(drawn(mark("linear"))?.getAttribute("href")).not.toBe(logo.light);
  cleanup();
  // A connector whose plugin was removed has no logo and keeps the plain plug.
  const gone = mark("plugin:removed:mail");
  expect(drawn(gone)).toBeNull();
  expect(gone.container.querySelector("svg")).toBeTruthy();
  cleanup();
  expect(drawn(mark("plugin:harbor:crm", null))).toBeNull();
});
