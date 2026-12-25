const LINK =
  /^\s*(?:\[[^\]]*\]\((ticketd:\/\/artifact\/[^)\s]+)\)|<?(ticketd:\/\/artifact\/[^)\s>]+)>?)\s*$/;

/** The versions a message pins with a link standing alone in a paragraph. */
export function loneArtifactVersions(source: string): Set<string> {
  const versions = new Set<string>();
  for (const paragraph of source.split(/\n\s*\n/)) {
    const links = paragraph
      .trim()
      .split("\n")
      .map((line) => LINK.exec(line));
    if (links.some((link) => !link)) continue;
    for (const link of links) {
      const version = (link![1] ?? link![2])!.split("~")[1];
      if (version) versions.add(version.replace(/\/+$/, ""));
    }
  }
  return versions;
}
