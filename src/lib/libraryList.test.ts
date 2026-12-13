import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createLibraryList } from "./libraryList";

const previous = [{ id: "old" }];
const current = [{ id: "new" }];

describe("library background reads", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal("requestIdleCallback", undefined);
  });
  afterEach(() => vi.unstubAllGlobals());

  it("does no work in a hidden window and shares the idle read with a fast first visit", async () => {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    let resolve!: (items: typeof current) => void;
    const load = vi.fn(() => new Promise<typeof current>((done) => { resolve = done; }));
    const list = createLibraryList(load, () => []);
    const stop = list.start();
    await vi.runAllTimersAsync();
    expect(load).not.toHaveBeenCalled();
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.runAllTimersAsync();
    expect(load).toHaveBeenCalledTimes(1);
    const changed = vi.fn();
    const leave = list.subscribe(changed);
    resolve(current);
    await list.read();
    expect(changed).toHaveBeenCalledTimes(1);
    leave();
    const leaveAgain = list.subscribe(changed);
    expect(list.getSnapshot().items).toBe(current);
    leaveAgain();
    stop();
    await vi.runAllTimersAsync();
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("ignores a prefetch that predates a mutation and finishes after the latest read", async () => {
    let finish!: (items: typeof previous) => void;
    const load = vi.fn(async () => current)
      .mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const list = createLibraryList(load, () => []);
    const stop = list.start();
    await vi.runAllTimersAsync();
    const first = list.read();
    list.invalidate();
    const leave = list.subscribe(vi.fn());
    await list.read();
    finish(previous);
    await first;
    expect(load).toHaveBeenCalledTimes(2);
    expect(list.getSnapshot().items).toBe(current);
    leave();
    stop();
  });

  it("retries a failed prefetch on navigation and reports only foreground failures", async () => {
    const load = vi.fn(async () => current)
      .mockRejectedValueOnce("idle failure").mockRejectedValueOnce("visible failure");
    const list = createLibraryList(load, () => []);
    const stop = list.start();
    await vi.runAllTimersAsync();
    expect(list.getSnapshot()).toEqual({ items: null, error: null });
    const leave = list.subscribe(vi.fn());
    await list.read();
    expect(list.getSnapshot().error?.message).toBe("visible failure");
    await list.read();
    expect(list.getSnapshot()).toEqual({ items: current, error: null });
    leave();
    stop();
  });

  it("does not duplicate a failed navigation read when the page mounts after the transition", async () => {
    const load = vi.fn(async () => current).mockRejectedValueOnce("transition failure");
    const list = createLibraryList(load, () => []);
    await list.read();
    // React Strict Mode 在同一次打开中会先解除再重建订阅。
    list.subscribe(vi.fn())();
    const leave = list.subscribe(vi.fn());
    await vi.runAllTimersAsync();
    expect(load).toHaveBeenCalledTimes(1);
    expect(list.getSnapshot().error?.message).toBe("transition failure");
    leave();
    const nextVisit = list.read();
    const leaveAgain = list.subscribe(vi.fn());
    await nextVisit;
    expect(list.getSnapshot().items).toBe(current);
    leaveAgain();
  });

  it("extends the warm range on resize without reloading data or previously decoded images", async () => {
    const load = vi.fn(async () => [...current, ...previous]);
    const decode = vi.fn(async () => {});
    vi.stubGlobal("Image", class { decode = decode; });
    vi.stubGlobal("innerHeight", 100);
    const list = createLibraryList(load, (items) => items.slice(0, window.innerHeight / 100).map(({ id }) => id));
    const stop = list.start();
    await vi.runAllTimersAsync();
    expect(decode).toHaveBeenCalledTimes(1);
    expect(list.thumbnailLoading("old")).toBe("lazy");
    vi.stubGlobal("innerHeight", 200);
    window.dispatchEvent(new Event("resize"));
    await vi.runAllTimersAsync();
    expect(decode).toHaveBeenCalledTimes(2);
    expect(list.thumbnailLoading("old")).toBe("eager");
    expect(load).toHaveBeenCalledTimes(1);
    stop();
  });

  it("warms one thumbnail at a time, drops obsolete work, and reuses unchanged images", async () => {
    const requests: string[] = [];
    let finish!: () => void;
    vi.stubGlobal("Image", class {
      src = "";
      decode() {
        requests.push(this.src);
        if (this.src === "old") return new Promise<void>((resolve) => { finish = resolve; });
        return this.src === "broken" ? Promise.reject(new Error("image")) : Promise.resolve();
      }
    });
    const list = createLibraryList(async () => [...previous, { id: "stale" }], (items) => items.map((item) => item.id));
    const stop = list.start();
    await vi.runAllTimersAsync();
    expect(requests).toEqual(["old"]);
    list.replace([{ id: "broken" }, ...current]);
    await vi.runAllTimersAsync();
    expect(requests).toEqual(["old"]);
    finish();
    await vi.runAllTimersAsync();
    list.replace([{ id: "extra" }, ...current]);
    await vi.runAllTimersAsync();
    expect(requests).toEqual(["old", "broken", "new", "extra"]);
    list.replace([{ id: "after-stop" }]);
    stop();
    await vi.runAllTimersAsync();
    expect(requests).not.toContain("after-stop");
  });
});
