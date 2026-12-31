/**
 * Pictures and recordings of a screen or window, taken by the page itself. The
 * web engine shows its own picker, so nothing is captured that the person did
 * not choose there.
 */

declare global {
  /** In the MediaRecorder standard, and not yet in TypeScript's DOM types. */
  interface MediaRecorderOptions {
    videoKeyFrameIntervalDuration?: number;
  }
}

export type DisplayRecording = {
  stop: () => void;
  /** Settles once recording has stopped, for whatever reason. */
  finished: Promise<{ file: File; reachedLimit: boolean }>;
};

/** A recording is kept in memory until it is saved, so it never grows past this. */
const MAX_RECORDING_BYTES = 100 * 1024 * 1024;
const BITS_PER_SECOND = 2_500_000;
/**
 * WebView2 hands over MP4 data only at a key frame, by default up to ten seconds
 * and several megabytes apart, which would lose that much at a limit.
 */
const KEY_FRAME_MS = 1000;
/**
 * A window can be resized while it is recorded. VP9 in WebM keeps the frame size
 * beside the frames, so it still plays; MP4's avc1 writes it once, and macOS
 * cannot open avc3, MP4's kind that does not. A whole screen keeps its size, so
 * it takes avc1, which more players know.
 */
const RECORDING_TYPES = [
  "video/webm;codecs=vp9",
  "video/mp4;codecs=avc1",
  "video/mp4",
  "video/webm",
];
/** Lets the picker leave the screen before the picture is taken. */
const PICKER_LEAVES_MS = 300;
/** A window that closes, or never draws, would otherwise be waited for forever. */
const FIRST_FRAME_MS = 5000;

/** The bytes of a Duration element: its ID, its size and an 8 byte number. */
const LENGTH_BYTES = 11;

/**
 * Chromium writes WebM without its length, and a player then shows none until it
 * has played to the end. This adds it to the Info element near the start. The
 * Segment around Info states no size and nothing points past it, so the file
 * stays valid. Anything not laid out that way is returned as it was.
 */
async function withWebmLength(recording: Blob, milliseconds: number) {
  const head = new Uint8Array(await recording.slice(0, 4096).arrayBuffer());
  // The ID of Info, then its size, which is small enough to take one byte.
  const info = head.findIndex((_, at) =>
    [0x15, 0x49, 0xa9, 0x66].every((byte, i) => head[at + i] === byte),
  );
  const size = head[info + 4] ?? 0;
  const length = (size & 0x7f) + LENGTH_BYTES;
  const end = info + 5 + (size & 0x7f);
  const stated = head
    .subarray(info + 5, end)
    .some((byte, i, all) => byte === 0x44 && all[i + 1] === 0x89);
  if (info < 0 || !(size & 0x80) || length >= 0x7f || stated) return recording;
  // Chromium counts in milliseconds, so the number is written as it is.
  const duration = new Uint8Array(LENGTH_BYTES);
  duration.set([0x44, 0x89, 0x88]);
  new DataView(duration.buffer).setFloat64(3, milliseconds);
  return new Blob([
    head.subarray(0, info + 4),
    new Uint8Array([0x80 | length]),
    head.subarray(info + 5, end),
    duration,
    recording.slice(end),
  ]);
}

async function recordingFile(
  parts: Blob[],
  type: string,
  milliseconds: number,
) {
  const webm = type === "video/webm";
  const data = new Blob(parts);
  return new File(
    [webm ? await withWebmLength(data, milliseconds) : data],
    `recording-${Date.now()}.${webm ? "webm" : "mp4"}`,
    { type },
  );
}

/** What the person picked, or null when they closed the picker. */
async function pickDisplay(): Promise<MediaStream | null> {
  try {
    return await navigator.mediaDevices.getDisplayMedia({
      video: { frameRate: 30 },
      audio: false,
    });
  } catch (reason) {
    if (reason instanceof DOMException && reason.name === "NotAllowedError")
      return null;
    throw reason;
  }
}

function release(stream: MediaStream) {
  for (const track of stream.getTracks()) track.stop();
}

export async function takeDisplayPicture(): Promise<File | null> {
  const stream = await pickDisplay();
  if (!stream) return null;
  try {
    const video = document.createElement("video");
    video.muted = true;
    video.srcObject = stream;
    await Promise.race([
      video.play(),
      new Promise((_, fail) => {
        const gone = () => fail(new Error("The screen gave no picture."));
        stream.getVideoTracks()[0]?.addEventListener("ended", gone);
        setTimeout(gone, FIRST_FRAME_MS);
      }),
    ]);
    await new Promise((done) => setTimeout(done, PICKER_LEAVES_MS));
    const canvas = document.createElement("canvas");
    canvas.width = video.videoWidth;
    canvas.height = video.videoHeight;
    canvas.getContext("2d")?.drawImage(video, 0, 0);
    const picture = await new Promise<Blob | null>((done) =>
      canvas.toBlob(done, "image/png"),
    );
    if (!picture) throw new Error("The screen gave no picture.");
    return new File([picture], `screenshot-${Date.now()}.png`, {
      type: "image/png",
    });
  } finally {
    release(stream);
  }
}

export async function startDisplayRecording(
  uploadLimit: number,
): Promise<DisplayRecording | null> {
  const stream = await pickDisplay();
  if (!stream) return null;
  try {
    const wholeScreen =
      stream.getVideoTracks()[0]?.getSettings().displaySurface === "monitor";
    const mimeType = RECORDING_TYPES.slice(wholeScreen ? 1 : 0).find((type) =>
      MediaRecorder.isTypeSupported(type),
    );
    const recorder = new MediaRecorder(stream, {
      ...(mimeType && { mimeType }),
      videoBitsPerSecond: BITS_PER_SECOND,
      videoKeyFrameIntervalDuration: KEY_FRAME_MS,
    });
    // Room is kept for the length a WebM recording is given afterwards.
    const limit = Math.min(uploadLimit, MAX_RECORDING_BYTES) - LENGTH_BYTES;
    const parts: Blob[] = [];
    let size = 0;
    let reachedLimit = false;
    let startedAt = 0;
    let keptAt = 0;
    const stop = () => {
      if (recorder.state !== "inactive") recorder.stop();
    };
    const finished = new Promise<{ file: File; reachedLimit: boolean }>(
      (done, fail) => {
        recorder.ondataavailable = ({ data }) => {
          // A recording plays up to its last whole piece, so one that does not
          // fit ends it, and what fitted is kept.
          reachedLimit ||= size + data.size > limit;
          if (reachedLimit) return stop();
          parts.push(data);
          size += data.size;
          keptAt = performance.now();
        };
        // An error stops the recorder too, after it hands over what it has.
        recorder.onstop = () => {
          release(stream);
          // The first piece may hold no pictures yet.
          if (reachedLimit && parts.length < 2)
            return fail(
              new Error("The upload limit is too small for this recording."),
            );
          if (!size) return fail(new Error("Nothing was recorded."));
          const type = recorder.mimeType.split(";")[0] || "video/webm";
          done(
            recordingFile(parts, type, keptAt - startedAt).then((file) => ({
              file,
              reachedLimit,
            })),
          );
        };
      },
    );
    // Closing the recorded window, or the engine's own Stop sharing, ends it too.
    stream.getVideoTracks()[0]?.addEventListener("ended", stop);
    startedAt = performance.now();
    recorder.start(1000);
    return { stop, finished };
  } catch (reason) {
    release(stream);
    throw reason;
  }
}
