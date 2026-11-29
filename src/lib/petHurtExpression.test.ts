import { clearMocks, mockConvertFileSrc } from "@tauri-apps/api/mocks";
import { describe, expect, it } from "vitest";
import type { PetAsset } from "../types";
import { petAlphaUrl, petUrl } from "./media";
import {
  augmentAssetWithAdoptedHit,
  augmentAssetWithBuiltinHurt,
  builtinHurtDurationMs,
  DSH_DUST_ACTION_FILE,
  DSH_DUST_HIT_ENTRY,
  DSH_RUB_ACTION_FILE,
  DSH_RUB_HIT_ENTRY,
  identifyCatalogSprite,
  isBuiltinHurtEntry,
  MAKIMA_DUST_ACTION_FILE,
  MAKIMA_DUST_HIT_ENTRY,
  MAKIMA_TIE_ACTION_FILE,
  MAKIMA_TIE_HIT_ENTRY,
  pickPetHurtMode,
} from "./petHurtExpression";
import { clickableAnimations, pickHitAnimation } from "./petActions";
import { commonPrefix } from "./petNames";

describe("petHurtExpression", () => {
  it("对大肥鱼（dsh-pet）与玛奇玛（makima-pixel）注入各自的双随机内置碰撞视频，且走 media:// 协议", () => {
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
      for (const entry of [DSH_DUST_HIT_ENTRY, DSH_RUB_HIT_ENTRY]) {
        expect(isBuiltinHurtEntry(entry)).toBe(true);
        const src = petUrl(whale.id, entry);
        expect(src.startsWith("media:") || src.includes("media.localhost")).toBe(true);
        expect(src).not.toContain("/assets/");
        expect(petAlphaUrl(src)).toContain("pet-alpha");
        expect(builtinHurtDurationMs(entry)).toBeGreaterThan(14000);
        expect(augmented.layout?.frames.some((f) => f.entry === entry)).toBe(true);
      }

      const forActionList = augmentAssetWithAdoptedHit(whale, "dsh-pet")!;
      expect(forActionList.animations).toEqual([
        "待机呼吸休闲.webm",
        DSH_DUST_HIT_ENTRY,
        DSH_RUB_HIT_ENTRY,
      ]);

      const withZipHits: PetAsset = {
        ...whale,
        animations: ["待机呼吸休闲.webm", DSH_DUST_ACTION_FILE, DSH_RUB_ACTION_FILE],
      };
      expect(augmentAssetWithAdoptedHit(withZipHits, "dsh-pet")).toBe(withZipHits);
      expect(augmentAssetWithBuiltinHurt(withZipHits, "dsh-pet")).toBe(withZipHits);

      const makima: PetAsset = {
        id: "pet-makima",
        name: "玛奇玛",
        path: "makima.zip",
        source: "https://github.com/Maxwilldoit/Pets#makima-pixel",
        entry: "makima_pixel/gifs/makima_idle.gif",
        animations: ["makima_pixel/gifs/makima_idle.gif", "makima_pixel/gifs/makima_wave.gif"],
        layout: {
          baseWidth: 202,
          baseHeight: 292,
          anchorX: 116.5,
          anchorY: 287,
          frames: [
            { entry: "makima_pixel/gifs/makima_idle.gif", width: 202, height: 292, anchorX: 116.5, anchorY: 287 },
          ],
        },
      };
      expect(identifyCatalogSprite(makima)).toBe("makima-pixel");
      const makimaAug = augmentAssetWithBuiltinHurt(makima, null)!;
      expect(makimaAug.animations).toEqual([
        "makima_pixel/gifs/makima_idle.gif",
        "makima_pixel/gifs/makima_wave.gif",
        MAKIMA_DUST_HIT_ENTRY,
        MAKIMA_TIE_HIT_ENTRY,
      ]);
      // 内置碰撞条目不参与日常点击轮换，也不破坏 makima_ 动作前缀裁剪
      expect(clickableAnimations(makimaAug)).toEqual([
        "makima_pixel/gifs/makima_idle.gif",
        "makima_pixel/gifs/makima_wave.gif",
      ]);
      expect(commonPrefix(makimaAug.animations)).toBe("makima_");
      expect(pickHitAnimation(makimaAug, makima.entry, () => 0.1)).toBe(MAKIMA_DUST_HIT_ENTRY);
      expect(pickHitAnimation(makimaAug, makima.entry, () => 0.9)).toBe(MAKIMA_TIE_HIT_ENTRY);
      for (const entry of [MAKIMA_DUST_HIT_ENTRY, MAKIMA_TIE_HIT_ENTRY]) {
        expect(builtinHurtDurationMs(entry)).toBeGreaterThan(14000);
        expect(makimaAug.actionBounds?.[entry]?.width).toBe(512);
        expect(makimaAug.actionBounds?.[entry]?.height).toBe(592);
      }
      const makimaWithNativeHits: PetAsset = {
        ...makima,
        animations: [...makima.animations, MAKIMA_DUST_ACTION_FILE, MAKIMA_TIE_ACTION_FILE],
      };
      expect(augmentAssetWithBuiltinHurt(makimaWithNativeHits, null)).toBe(makimaWithNativeHits);

      const genericSprite: PetAsset = {
        id: "pet-clawd",
        name: "Clawd",
        path: "clawd.zip",
        source: "https://github.com/Maxwilldoit/Pets#clawd",
        entry: "clawd/idle.gif",
        animations: ["clawd/idle.gif"],
      };
      expect(identifyCatalogSprite(genericSprite)).toBeNull();
      expect(augmentAssetWithBuiltinHurt(genericSprite, null)).toBe(genericSprite);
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
