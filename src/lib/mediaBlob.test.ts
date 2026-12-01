import { afterEach, describe, expect, it, vi } from "vitest";
import { acquireMediaUrl, needsBlobMedia } from "./mediaBlob";

const LINUX = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko)";
const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)";
const WINDOWS = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0";

// Node 22's undici Response doesn't take jsdom's Blob as a body, so stub just what the code reads
const fetched = (blob: Blob | null, status = 200) =>
  ({ ok: status >= 200 && status < 300, status, blob: async () => blob ?? new Blob([]) }) as unknown as Response;

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("media:// 音视频在 Linux 上换成 Blob", () => {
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
