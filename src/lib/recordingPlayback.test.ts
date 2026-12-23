import { afterEach, expect, it, vi } from "vitest";
import { attachRecording } from "./recordingPlayback";

vi.mock("./media", () => ({
  recordingUrl: () => "media://localhost/recording%2Fclip",
  recordingIndexUrl: () => "media://localhost/recording-index%2Fclip",
}));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

class BufferStub extends EventTarget {
  buffered = { length: 0 };
  abort = vi.fn();
  remove = vi.fn(() => this.update(0));
  appendBuffer = vi.fn(() => this.update(1));
  private update(length: number) {
    this.buffered.length = length;
    queueMicrotask(() => this.dispatchEvent(new Event("updateend")));
  }
}

class SourceStub extends EventTarget {
  static isTypeSupported = () => true;
  readyState = "open";
  duration = 0;
  buffer = new BufferStub();
  addSourceBuffer = () => this.buffer;
  endOfStream = vi.fn(() => { this.readyState = "ended"; });
}

function player(shortRead = false) {
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Linux");
  vi.stubGlobal("MediaSource", SourceStub);
  let source: SourceStub;
  const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  vi.spyOn(URL, "createObjectURL").mockImplementation((object) => {
    source = object as unknown as SourceStub;
    queueMicrotask(() => source.dispatchEvent(new Event("sourceopen")));
    return "blob:recording";
  });
  const ranges: string[] = [];
  const request = vi.fn(async (url: string, init: RequestInit) => {
    if (url.includes("recording-index")) return Response.json({
      bytes: 300, duration: 30, points: [[0, 10], [5, 50], [10, 100], [15, 150], [20, 200], [25, 250]],
    });
    const range = new Headers(init.headers).get("Range")!;
    ranges.push(range);
    const [start, end] = range.slice(6).split("-").map(Number);
    return new Response(new Uint8Array(end - start + (shortRead ? 0 : 1)), {
      status: 206, headers: { "Content-Range": `bytes ${start}-${end}/300` },
    });
  });
  vi.stubGlobal("fetch", request);
  const video = document.createElement("video");
  const release = attachRecording(video, "clip");
  const seek = (time: number) => {
    video.currentTime = time;
    video.dispatchEvent(new Event("seeking"));
  };
  return { get source() { return source; }, ranges, request, release, revoke, seek, video };
}

it("只预读附近的分片，跳至结尾后仍能从前面的关键帧继续播放", async () => {
  const test = player();
  const { ranges, release, revoke, seek } = test;
  await vi.waitFor(() => expect(ranges).toEqual(["bytes=0-49", "bytes=50-99"]));
  const { source } = test;
  expect(source.duration).toBe(30);
  seek(28);
  await vi.waitFor(() => expect(source.endOfStream).toHaveBeenCalledWith());
  expect(ranges.at(-1)).toBe("bytes=250-299");
  seek(11);
  await vi.waitFor(() => expect(ranges.slice(-2)).toEqual(["bytes=100-149", "bytes=150-199"]));
  expect(source.buffer.remove).toHaveBeenCalledTimes(2);
  release();
  expect(revoke).toHaveBeenCalledWith("blob:recording");
});

it("短读时拒绝将不完整的分片送入解码器", async () => {
  const test = player(true);
  await vi.waitFor(() => expect(test.source.endOfStream).toHaveBeenCalledWith("decode"));
  expect(test.source.buffer.appendBuffer).not.toHaveBeenCalled();
  test.release();
});

it("关闭预览取消索引请求，迟到的响应不会重新打开录像", async () => {
  const { request, release, video } = player();
  release();
  expect(request.mock.calls[0][1].signal?.aborted).toBe(true);
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(request).toHaveBeenCalledTimes(1);
  expect(video.src).toBe("");
});
