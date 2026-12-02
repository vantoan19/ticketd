// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { Button } from "@/components/ui/button";
import { Card, CardBody, CardFooter, CardHeader } from "@/components/ui/card";

afterEach(cleanup);

it("lends the card look to the element that carries the landmark", () => {
  render(
    <Card asChild>
      <section aria-labelledby="t">
        <CardHeader>
          <h2 id="t">Connection</h2>
        </CardHeader>
        <CardBody>Connected</CardBody>
        <CardFooter>Read-only</CardFooter>
      </section>
    </Card>,
  );
  const card = screen.getByRole("region", { name: "Connection" });
  expect(card.getAttribute("data-slot")).toBe("card");
  expect(card.contains(screen.getByText("Connected"))).toBe(true);
  expect(card.contains(screen.getByText("Read-only"))).toBe(true);
});

it("renders F2 leading and trailing action slots on CardFooter with compact or wide sizing", () => {
  render(
    <Card>
      <CardBody>Pending command</CardBody>
      <CardFooter
        size="wide"
        leading={
          <Button variant="ghost" size="compact">
            Deny
          </Button>
        }
        trailing={
          <>
            <Button variant="outline" size="compact">
              Allow for session
            </Button>
            <Button size="compact">Allow once</Button>
          </>
        }
      />
    </Card>,
  );

  const footer = document.querySelector('[data-slot="card-footer"]');
  expect(footer?.getAttribute("data-size")).toBe("wide");

  const leading = footer?.querySelector('[data-slot="card-footer-leading"]');
  const trailing = footer?.querySelector('[data-slot="card-footer-trailing"]');
  expect(leading?.contains(screen.getByRole("button", { name: "Deny" }))).toBe(
    true,
  );
  expect(
    trailing?.contains(
      screen.getByRole("button", { name: "Allow for session" }),
    ),
  ).toBe(true);
  expect(
    trailing?.contains(screen.getByRole("button", { name: "Allow once" })),
  ).toBe(true);
});

it("omits an empty leading wrapper when leading is falsy and keeps trailing anchored", () => {
  render(
    <Card>
      <CardBody>Summary</CardBody>
      <CardFooter
        leading={false}
        trailing={<Button size="compact">Open</Button>}
      />
    </Card>,
  );

  const footer = document.querySelector('[data-slot="card-footer"]');
  expect(footer?.getAttribute("data-size")).toBe("compact");
  expect(footer?.querySelector('[data-slot="card-footer-leading"]')).toBeNull();
  const trailing = footer?.querySelector('[data-slot="card-footer-trailing"]');
  expect(trailing?.contains(screen.getByRole("button", { name: "Open" }))).toBe(
    true,
  );
});

it("places children in the trailing slot when leading is supplied without trailing", () => {
  render(
    <Card>
      <CardBody>Notice</CardBody>
      <CardFooter
        leading={
          <Button variant="link" size="inline">
            Learn more
          </Button>
        }
      >
        <Button size="compact">Retry</Button>
      </CardFooter>
    </Card>,
  );

  const footer = document.querySelector('[data-slot="card-footer"]');
  expect(
    footer
      ?.querySelector('[data-slot="card-footer-leading"]')
      ?.contains(screen.getByRole("button", { name: "Learn more" })),
  ).toBe(true);
  expect(
    footer
      ?.querySelector('[data-slot="card-footer-trailing"]')
      ?.contains(screen.getByRole("button", { name: "Retry" })),
  ).toBe(true);
});
