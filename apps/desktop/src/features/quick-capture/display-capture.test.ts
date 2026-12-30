// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { defaultQuickCaptureClient } from "./client";
import { startDisplayRecording, takeDisplayPicture } from "./display-capture";

const stages: string[] = [];
vi.mock("@/lib/api/bridge-failure", async (real) => ({
  ...(await real<object>()),
  invoke: async (_: string, { stage }: { stage: string }) => {
    stages.push(stage);
  },
}));

const MB = 1024 * 1024;

class FakeRecorder {
  static last: FakeRecorder;
  static isTypeSupported = (type: string) => type.startsWith("video/mp4");
  state: RecordingState = "inactive";
  mimeType: string;
  ondataavailable: (event: { data: Blob }) => void = () => {};
  onstop: () => void = () => {};
  onerror: () => void = () => {};
  /** As the engine does it: the error, then what it has, then the stop. */
  fail() {
    this.onerror();
    this.stop();
  }
  constructor(
    _: MediaStream,
    readonly options: {
      mimeType?: string;
      videoKeyFrameIntervalDuration?: number;
    },
  ) {
    this.mimeType = options.mimeType ?? "";
    FakeRecorder.last = this;
  }
  start() {
    this.state = "recording";
  }
  stop() {
    this.state = "inactive";
    this.ondataavailable({ data: new Blob(["tail"]) });
    this.onstop();
  }
  write(bytes: number) {
    this.ondataavailable({ data: new Blob([new Uint8Array(bytes)]) });
  }
}

let displaySurface = "window";
const track = Object.assign(new EventTarget(), {
  stop: vi.fn(),
  getSettings: () => ({ displaySurface }),
});
const getDisplayMedia = vi.fn();

beforeEach(() => {
  stages.length = 0;
  track.stop.mockClear();
  getDisplayMedia.mockReset().mockResolvedValue({
    getTracks: () => [track],
    getVideoTracks: () => [track],
  });
  vi.stubGlobal("MediaRecorder", FakeRecorder);
  vi.stubGlobal("navigator", { mediaDevices: { getDisplayMedia } });
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

test("closing the picker is not a failure", async () => {
  getDisplayMedia.mockRejectedValue(new DOMException("no", "NotAllowedError"));
  expect(await startDisplayRecording(MB)).toBeNull();
  expect(await takeDisplayPicture()).toBeNull();
});

test("a capture the system refuses is reported", async () => {
  getDisplayMedia.mockRejectedValue(new DOMException("no", "NotReadableError"));
  await expect(startDisplayRecording(MB)).rejects.toThrow("no");
});

test.each([
  ["Stop", (stop: () => void) => stop()],
  [
    "the recorded window closing",
    () => track.dispatchEvent(new Event("ended")),
  ],
  ["an engine error", () => FakeRecorder.last.fail()],
])("%s ends the recording and lets go of the screen", async (_, end) => {
  const recording = await startDisplayRecording(MB);
  FakeRecorder.last.write(10);
  expect(track.stop).not.toHaveBeenCalled();
  end(recording!.stop);
  const { file, reachedLimit } = await recording!.finished;
  expect(file.name).toMatch(/^recording-\d+\.mp4$/);
  expect(file.type).toBe("video/mp4");
  expect(file.size).toBe(14);
  expect(reachedLimit).toBe(false);
  expect(track.stop).toHaveBeenCalled();
});

test.each([
  ["window", "avc3"],
  ["monitor", "avc1"],
])("a recorded %s is written as %s", async (surface, codec) => {
  displaySurface = surface;
  await startDisplayRecording(MB);
  expect(FakeRecorder.last.mimeType).toBe(`video/mp4;codecs=${codec}`);
});

test("a recording ends with the last piece that fits the upload limit", async () => {
  const recording = await startDisplayRecording(5 * MB);
  // Pieces of MP4 come only as often as key frames do.
  expect(FakeRecorder.last.options.videoKeyFrameIntervalDuration).toBe(1000);
  FakeRecorder.last.write(2 * MB);
  FakeRecorder.last.write(2 * MB);
  expect(FakeRecorder.last.state).toBe("recording");
  FakeRecorder.last.write(2 * MB);
  const { file, reachedLimit } = await recording!.finished;
  expect(reachedLimit).toBe(true);
  // The tail written on stopping would leave a gap before it.
  expect(file.size).toBe(4 * MB);
});

test("a limit too small for any picture is reported", async () => {
  const recording = await startDisplayRecording(MB);
  const refused = expect(recording!.finished).rejects.toThrow("too small");
  FakeRecorder.last.write(100);
  FakeRecorder.last.write(2 * MB);
  await refused;
});

test("a window that closes before it is drawn does not leave Screenshot waiting", async () => {
  vi.spyOn(HTMLMediaElement.prototype, "play").mockReturnValue(
    new Promise(() => {}),
  );
  const picture = takeDisplayPicture();
  const refused = expect(picture).rejects.toThrow(
    "The screen gave no picture.",
  );
  await vi.waitFor(() => expect(HTMLMediaElement.prototype.play).toBeCalled());
  track.dispatchEvent(new Event("ended"));
  await refused;
  expect(track.stop).toHaveBeenCalled();
});

test("the window is put back last, however a capture ends", async () => {
  const { captureDisplay, recordDisplay } = defaultQuickCaptureClient;

  const recording = await recordDisplay(MB);
  expect(stages).toEqual(["picking", "recording"]);
  recording!.stop();
  await recording!.finished;
  expect(stages).toEqual(["picking", "recording", "idle"]);

  const cancelled = new DOMException("no", "NotAllowedError");
  const refused = new DOMException("no", "NotReadableError");
  for (const reason of [cancelled, refused])
    for (const capture of [captureDisplay, () => recordDisplay(MB)]) {
      stages.length = 0;
      getDisplayMedia.mockRejectedValue(reason);
      await capture().catch(() => {});
      expect(stages).toEqual(["picking", "idle"]);
    }
});
