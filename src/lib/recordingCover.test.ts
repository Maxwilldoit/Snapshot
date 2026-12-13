import { afterEach, expect, it, vi } from "vitest";
import { clearRecordingCovers, requestRecordingCover } from "./recordingCover";
import { setupTauriMock } from "../test/tauri";

afterEach(() => {
  clearRecordingCovers();
  vi.restoreAllMocks();
});

it("serializes decoding, skips unmounted tiles and shares a compressed cover on remount", async () => {
  setupTauriMock(() => undefined);
  const create = vi.spyOn(document, "createElement");
  const videos = () => create.mock.results.map((entry) => entry.value).filter((el) => el instanceof HTMLVideoElement);
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
  const drawImage = vi.fn();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ drawImage } as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((cb) => cb(new Blob(["cover"])));
  const listener = vi.fn();
  const cancel = requestRecordingCover("a", "1", listener);
  const skip = requestRecordingCover("b", "2", listener);
  requestRecordingCover("c", "3", listener);
  requestRecordingCover("c", "3", listener);
  await Promise.resolve();
  expect(videos()).toHaveLength(1);
  skip();
  cancel();
  await Promise.resolve();
  expect(videos()).toHaveLength(2);
  const video = videos()[1];
  Object.defineProperties(video, { videoWidth: { value: 3840 }, videoHeight: { value: 2160 }, duration: { value: 3 } });
  video.dispatchEvent(new Event("loadeddata"));
  expect(drawImage).toHaveBeenCalledWith(video, 0, 0, 480, 270);
  expect(listener).toHaveBeenCalledWith(expect.objectContaining({ width: 3840, height: 2160, durationMs: 3000 }));
  expect(video.hasAttribute("src")).toBe(false);
  requestRecordingCover("c", "3", listener);
  await Promise.resolve();
  expect(videos()).toHaveLength(2);
  expect(listener).toHaveBeenCalledTimes(2);
});
