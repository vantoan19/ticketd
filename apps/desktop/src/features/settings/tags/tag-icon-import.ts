const imageTypes = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  webp: "image/webp",
  gif: "image/gif",
  svg: "image/svg+xml",
};

export const tagIconFileTypes = Object.keys(imageTypes)
  .map((extension) => `.${extension}`)
  .join(",");

const MAX_FILE_SIZE = 10 * 1024 * 1024;
const MAX_IMAGE_PIXELS = 24_000_000;
const THUMBNAIL_SIZE = 96;
const PNG_PREFIX = "data:image/png;base64,";

export async function readTagIcon(file: File): Promise<string> {
  const extension = file.name.split(".").at(-1)?.toLowerCase() ?? "";
  const mime = imageTypes[extension as keyof typeof imageTypes];
  const type =
    mime ?? Object.values(imageTypes).find((value) => value === file.type);
  if (!type) throw new Error("Choose a PNG, JPEG, WebP, GIF or SVG image.");
  if (file.size > MAX_FILE_SIZE)
    throw new Error("Choose an image under 10 MB.");

  // Load SVG as an image so its scripts and external resources are disabled.
  // A data URL works inside the desktop WebView's existing image CSP.
  const source = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.addEventListener("load", () => {
      if (typeof reader.result === "string") resolve(reader.result);
      else reject(new Error("Couldn’t read this image. Choose another file."));
    });
    reader.addEventListener("error", () => {
      reject(new Error("Couldn’t read this image. Choose another file."));
    });
    reader.readAsDataURL(file.slice(0, file.size, type));
  });
  const picture = new Image();
  try {
    picture.src = source;
    await picture.decode();
  } catch {
    throw new Error("Couldn’t read this image. Choose another file.");
  }

  const { naturalWidth: width, naturalHeight: height } = picture;
  if (!width || !height)
    throw new Error("The image has no visible dimensions.");
  if (width * height > MAX_IMAGE_PIXELS)
    throw new Error("Choose an image with at most 24 megapixels.");

  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = THUMBNAIL_SIZE;
  const context = canvas.getContext("2d");
  if (!context) throw new Error("Couldn’t prepare an image preview.");
  const scale = THUMBNAIL_SIZE / Math.max(width, height);
  const scaledWidth = width * scale;
  const scaledHeight = height * scale;
  try {
    // Canvas takes the default image (the first frame for GIF).
    context.drawImage(
      picture,
      (THUMBNAIL_SIZE - scaledWidth) / 2,
      (THUMBNAIL_SIZE - scaledHeight) / 2,
      scaledWidth,
      scaledHeight,
    );
    const png = canvas.toDataURL("image/png");
    if (png.startsWith(PNG_PREFIX)) return png.slice(PNG_PREFIX.length);
  } catch {
    throw new Error("Couldn’t prepare this image. Choose another file.");
  }
  throw new Error("Couldn’t prepare an image preview.");
}
