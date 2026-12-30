// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { startDisplayRecording, takeDisplayPicture } from "./display-capture";

const MB = 1024 * 1024;

class FakeRecorder {
  static last: FakeRecorder;
  static isTypeSupported = (type: string) => type.startsWith("video/mp4");
  state: RecordingState = "inactive";
  mimeType: string;
  ondataavailable: (event: { data: Blob }) => void = () => {};
  onstop: () => void = () => {};
  onerror: () => void = () => {};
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

const track = Object.assign(new EventTarget(), { stop: vi.fn() });
const getDisplayMedia = vi.fn();

beforeEach(() => {
  track.stop.mockClear();
  getDisplayMedia.mockReset().mockResolvedValue({
    getTracks: () => [track],
    getVideoTracks: () => [track],
  });
  vi.stubGlobal("MediaRecorder", FakeRecorder);
  vi.stubGlobal("navigator", { mediaDevices: { getDisplayMedia } });
});
afterEach(() => vi.unstubAllGlobals());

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

test("a recording stops by itself while it still fits the upload limit", async () => {
  const recording = await startDisplayRecording(20 * MB);
  // Pieces of MP4 come only as often as key frames do.
  expect(FakeRecorder.last.options.videoKeyFrameIntervalDuration).toBe(1000);
  FakeRecorder.last.write(15.9 * MB);
  expect(FakeRecorder.last.state).toBe("recording");
  FakeRecorder.last.write(0.3 * MB);
  const { file, reachedLimit } = await recording!.finished;
  expect(reachedLimit).toBe(true);
  expect(file.size).toBeLessThanOrEqual(20 * MB);
});
