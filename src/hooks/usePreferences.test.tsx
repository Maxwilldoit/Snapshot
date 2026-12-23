import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { usePreferences } from "./usePreferences";
import type { Settings } from "../types";

const { onSaved, notify, savePreferences } = vi.hoisted(() => ({
  onSaved: vi.fn(),
  notify: vi.fn(),
  savePreferences: vi.fn(),
}));

vi.mock("../lib/backend", () => ({ savePreferences }));
vi.mock("../app/context", () => ({
  useApp: () => ({ onSaved, notify }),
  errorText: (error: unknown) => String(error),
}));

describe("usePreferences", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("按调用顺序保存，旧请求不会越过新请求", async () => {
    let finishFirst!: (settings: Settings) => void;
    savePreferences
      .mockImplementationOnce(() => new Promise<Settings>((resolve) => { finishFirst = resolve; }))
      .mockResolvedValueOnce({ petScale: 120 } as Settings);
    const { result } = renderHook(() => usePreferences());

    let first!: Promise<void>;
    let second!: Promise<void>;
    act(() => {
      first = result.current({ petScale: 100 });
      second = result.current({ petScale: 120 });
    });
    await waitFor(() => expect(savePreferences).toHaveBeenCalledTimes(1));
    expect(savePreferences).toHaveBeenLastCalledWith({ petScale: 100 });

    await act(async () => {
      finishFirst({ petScale: 100 } as Settings);
      await first;
    });
    await waitFor(() => expect(savePreferences).toHaveBeenCalledTimes(2));
    expect(savePreferences).toHaveBeenLastCalledWith({ petScale: 120 });
    await act(async () => { await second; });
    expect(onSaved.mock.calls.map(([settings]) => settings.petScale)).toEqual([100, 120]);
  });

  it("一次保存失败不会阻塞后续操作", async () => {
    savePreferences
      .mockRejectedValueOnce(new Error("disk full"))
      .mockResolvedValueOnce({ petScale: 120 } as Settings);
    const { result } = renderHook(() => usePreferences());

    let first!: Promise<void>;
    let second!: Promise<void>;
    await act(async () => {
      first = result.current({ petScale: 100 });
      second = result.current({ petScale: 120 });
      await Promise.all([first, second]);
    });

    expect(notify).toHaveBeenCalledWith("Error: disk full", "error");
    expect(onSaved).toHaveBeenCalledWith({ petScale: 120 });
  });
});
