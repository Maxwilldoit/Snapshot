import { clearMocks, mockConvertFileSrc } from "@tauri-apps/api/mocks";
import { describe, expect, it } from "vitest";
import type { PetAsset } from "../types";
import { petAlphaUrl, petUrl } from "./media";
import {
  augmentAssetWithAdoptedHit,
  augmentAssetWithBuiltinHurt,
  builtinHurtDurationMs,
  DSH_OUCH_ACTION_FILE,
  DSH_OUCH_HIT_ENTRY,
  identifyCatalogSprite,
  isBuiltinHurtEntry,
  pickPetHurtMode,
} from "./petHurtExpression";

describe("petHurtExpression", () => {
  it("仅对大肥鱼（dsh-pet）注入内置晕乎乎摇晃恢复碰撞视频，且走 media:// 协议而非前端静态资源", () => {
    const originalUa = navigator.userAgent;
    Object.defineProperty(navigator, "userAgent", {
      configurable: true,
      value: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_0) AppleWebKit/605.1.15",
    });
    mockConvertFileSrc("macos");
    try {
      const whale: PetAsset = {
        id: "pet-whale",
        name: "大肥鱼",
        path: "dsh-pet-whale.zip",
        source: "https://github.com/Maxwilldoit/Pets#dsh-pet-whale",
        entry: "待机呼吸休闲.webm",
        animations: ["待机呼吸休闲.webm"],
      };
      const augmented = augmentAssetWithBuiltinHurt(whale, "dsh-pet")!;
      expect(isBuiltinHurtEntry(DSH_OUCH_HIT_ENTRY)).toBe(true);
      const src = petUrl(whale.id, DSH_OUCH_HIT_ENTRY);
      expect(src.startsWith("media:") || src.includes("media.localhost")).toBe(true);
      expect(src).not.toContain("/assets/");
      expect(petAlphaUrl(src)).toContain("pet-alpha");
      expect(builtinHurtDurationMs(DSH_OUCH_HIT_ENTRY)).toBeGreaterThan(14000);
      expect(augmented.layout?.frames.some((f) => f.entry === DSH_OUCH_HIT_ENTRY)).toBe(true);

      const forActionList = augmentAssetWithAdoptedHit(whale, "dsh-pet")!;
      expect(forActionList.animations).toEqual(["待机呼吸休闲.webm", DSH_OUCH_HIT_ENTRY]);

      const withZipOuch: PetAsset = {
        ...whale,
        animations: ["待机呼吸休闲.webm", DSH_OUCH_ACTION_FILE],
      };
      expect(augmentAssetWithAdoptedHit(withZipOuch, "dsh-pet")).toBe(withZipOuch);
      expect(augmentAssetWithBuiltinHurt(withZipOuch, "dsh-pet")).toBe(withZipOuch);

      const makima: PetAsset = {
        id: "pet-makima",
        name: "玛奇玛",
        path: "makima.zip",
        source: "https://github.com/Maxwilldoit/Pets#makima-pixel",
        entry: "makima_pixel/gifs/makima_idle.gif",
        animations: ["makima_pixel/gifs/makima_idle.gif"],
      };
      expect(identifyCatalogSprite(makima)).toBeNull();
      expect(augmentAssetWithBuiltinHurt(makima, null)).toBe(makima);
    } finally {
      clearMocks();
      Object.defineProperty(navigator, "userAgent", { configurable: true, value: originalUa });
    }
  });

  it("按碰撞方向与速度轮换忍痛与眩晕模式", () => {
    expect(pickPetHurtMode("left", 500, 0)).toBe("wince");
    expect(pickPetHurtMode("left", 500, 2)).toBe("dizzy");
    expect(pickPetHurtMode("floor", 500, 0)).toBe("dizzy");
    expect(pickPetHurtMode("right", 1100, 0)).toBe("dizzy");
  });
});
