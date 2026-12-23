import { afterEach, describe, expect, it, vi } from "vitest";
import { acquireMediaUrl, needsBlobMedia, readBlobAsDataUrl } from "./mediaBlob";

const LINUX = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko)";
const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)";
const WINDOWS = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0";

// Node 22's undici Response doesn't take jsdom's Blob as a body, so stub just what the code reads
const fetched = (blob: Blob | null, status = 200) =>
  ({ ok: status >= 200 && status < 300, status, blob: async () => blob ?? new Blob([]) }) as unknown as Response;

const fragment = (bytes: string, range: string) => ({
  ...fetched(new Blob([bytes], { type: "video/mp4" }), 206),
  headers: new Headers({ "Content-Range": range }),
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("media:// 音视频在 Linux 上换成 Blob", () => {
  const movie = "media://localhost/recording%2Ftest.mp4";

  it("按实际分片长度续取到最后一个字节，共享完整录像", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue(LINUX);
    const request = vi.fn()
      .mockResolvedValueOnce(fragment("abc", "bytes 0-2/7"))
      .mockResolvedValueOnce(fragment("def", "bytes 3-5/7"))
      .mockResolvedValueOnce(fragment("g", "bytes 6-6/7"));
    vi.stubGlobal("fetch", request);
    const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:clip");
    const first = acquireMediaUrl(movie);
    const other = acquireMediaUrl(movie);
    first.release();
    expect(await other.url).toBe("blob:clip");
    expect(request.mock.calls.map(([, init]) => init.headers?.Range)).toEqual([
      undefined, "bytes=3-", "bytes=6-",
    ]);
    expect(create).toHaveBeenCalledTimes(1);
    const blob = create.mock.calls[0][0] as Blob;
    expect(blob.type).toBe("video/mp4");
    expect(await readBlobAsDataUrl(blob)).toBe(`data:video/mp4;base64,${btoa("abcdefg")}`);
    other.release();
  });

  it.each([
    ["重复区间", fragment("abc", "bytes 0-2/6")],
    ["缺口", fragment("ef", "bytes 4-5/6")],
    ["总长度改变", fragment("def", "bytes 3-5/8")],
    ["短读", fragment("de", "bytes 3-5/6")],
    ["缺少区间", fragment("def", "")],
    ["意外的整段响应", fetched(new Blob(["abcdef"]))],
  ])("遇到%s时不会把截断的录像交给播放器", async (_, invalid) => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue(LINUX);
    const request = vi.fn()
      .mockResolvedValueOnce(fragment("abc", "bytes 0-2/6"))
      .mockResolvedValueOnce(invalid);
    vi.stubGlobal("fetch", request);
    const create = vi.spyOn(URL, "createObjectURL");
    const held = acquireMediaUrl(movie);
    expect(await held.url).toBe(movie);
    expect(request).toHaveBeenCalledTimes(2);
    expect(create).not.toHaveBeenCalled();
    held.release();
  });

  it("最后一个播放器关闭就取消尚未完成的读取", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue(LINUX);
    const request = vi.fn((_src, { signal }) => new Promise((_, reject) => {
      signal.addEventListener("abort", () => reject(signal.reason));
    }));
    vi.stubGlobal("fetch", request);
    const first = acquireMediaUrl(movie);
    const other = acquireMediaUrl(movie);
    const { signal } = request.mock.calls[0][1];
    first.release();
    expect(signal.aborted).toBe(false);
    other.release();
    expect(signal.aborted).toBe(true);
    expect(await first.url).toBe(movie);
  });

  it("只在 Linux 上、只对 media:// 地址绕 Blob", () => {
    const agent = vi.spyOn(navigator, "userAgent", "get");
    agent.mockReturnValue(LINUX);
    expect(needsBlobMedia("media://localhost/pet%2Fa%2Fidle.webm")).toBe(true);
    expect(needsBlobMedia("blob:abc")).toBe(false);
    agent.mockReturnValue(MAC);
    expect(needsBlobMedia("media://localhost/pet%2Fa%2Fidle.webm")).toBe(false);
    agent.mockReturnValue(WINDOWS);
    expect(needsBlobMedia("http://media.localhost/pet%2Fa%2Fidle.webm")).toBe(false);
  });

  it("WebM 转为内存 data: 地址规避 GStreamer Range 错位，松手后清缓存；取不到时退回原地址", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue(LINUX);
    let seq = 0;
    const fetchMock = vi.fn(async (input: RequestInfo | URL) =>
      String(input).includes("missing")
        ? fetched(null, 404)
        : fetched(new Blob([`webm-${++seq}`], { type: "video/webm" })));
    vi.stubGlobal("fetch", fetchMock);
    const create = vi.spyOn(URL, "createObjectURL");

    const src = "media://localhost/pet%2Fa%2Fidle.webm";
    const first = acquireMediaUrl(src);
    const second = acquireMediaUrl(src);
    expect(first.direct).toBe(false);
    const resolvedFirst = await first.url;
    expect(resolvedFirst).toMatch(/^data:video\/webm;base64,/);
    expect(await second.url).toBe(resolvedFirst);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(create).not.toHaveBeenCalled();

    first.release();
    first.release();
    // 仍有第二个使用者持有，继续复用缓存
    const third = acquireMediaUrl(src);
    expect(await third.url).toBe(resolvedFirst);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    second.release();
    third.release();

    // 全部松手后再用会重新取一份
    const again = acquireMediaUrl(src);
    const resolvedAgain = await again.url;
    expect(resolvedAgain).toMatch(/^data:video\/webm;base64,/);
    expect(resolvedAgain).not.toBe(resolvedFirst);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    again.release();

    const missing = acquireMediaUrl("media://localhost/pet%2Fmissing.webm");
    expect(await missing.url).toBe("media://localhost/pet%2Fmissing.webm");
    missing.release();
  });

  it("非 WebM 音效仍走 Blob 对象地址并在最后一个使用者松手时撤销", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue(LINUX);
    const fetchMock = vi.fn(async () => fetched(new Blob(["mp3"], { type: "audio/mpeg" })));
    vi.stubGlobal("fetch", fetchMock);
    let next = 0;
    const create = vi.spyOn(URL, "createObjectURL").mockImplementation(() => `blob:sound-${++next}`);
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});

    const src = "media://localhost/sound%2Fshutter.mp3";
    const first = acquireMediaUrl(src);
    const second = acquireMediaUrl(src);
    expect(await first.url).toBe("blob:sound-1");
    expect(await second.url).toBe("blob:sound-1");
    expect(create).toHaveBeenCalledTimes(1);

    first.release();
    expect(revoke).not.toHaveBeenCalled();
    second.release();
    expect(revoke).toHaveBeenCalledWith("blob:sound-1");
  });
});
