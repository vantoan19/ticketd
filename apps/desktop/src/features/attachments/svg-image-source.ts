/** Use this URL only as an image source, so SVG scripts and links stay inert. */
export const svgImageSource = (source: string) =>
  `data:image/svg+xml;charset=utf-8,${encodeURIComponent(source)}`;
