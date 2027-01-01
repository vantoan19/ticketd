import type { ReactNode } from "react";
import {
  ConnectorLogosContext,
  useInstalledConnectorLogos,
} from "./connector-logos";

/** Gives what it holds the logos of the plugin connectors among `ids`. */
export function ConnectorLogos({
  ids,
  children,
}: {
  ids: readonly (string | null | undefined)[];
  children: ReactNode;
}) {
  const logos = useInstalledConnectorLogos(
    ids.some((id) => id?.startsWith("plugin:")),
  );
  return (
    <ConnectorLogosContext value={logos}>{children}</ConnectorLogosContext>
  );
}
