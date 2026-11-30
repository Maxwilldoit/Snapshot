import { clearMocks, mockConvertFileSrc } from "@tauri-apps/api/mocks";
import { describe, expect, it } from "vitest";
import type { PetAsset } from "../types";
import { petAlphaUrl, petUrl } from "./media";
import { clickableAnimations, pickHitAnimation } from "./petActions";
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
  pickPetHurtMode,
} from "./petHurtExpression";

describe("petHurtExpression", () => {
  it("仅对大肥鱼（dsh-pet）注入内置倒地恢复（拍拍灰 / 歪头摸头）两版碰撞视频，且走 media:// 协议而非前端静态资源", () => {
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
        animations: ["makima_pixel/gifs/makima_idle.gif"],
      };
      expect(identifyCatalogSprite(makima)).toBeNull();
      expect(augmentAssetWithBuiltinHurt(makima, null)).toBe(makima);

      const makimaVideo: PetAsset = {
        id: "pet-makima-video",
        name: "玛奇玛（视频版）",
        path: "makima-video.zip",
        entry: "makima_video/makima_idle.webm",
        animations: [
          "makima_video/makima_idle.webm",
          "makima_video/makima_wave.webm",
          "makima_video/makima_walk_left.webm",
          "makima_video/碰撞回应-歪头比枪Bang.webm",
          "makima_video/碰撞回应-食指抵唇噤声.webm",
          "makima_video/碰撞回应-轻抚额角浅叹.webm",
          "makima_video/碰撞回应-轻撩耳畔发丝.webm",
          "makima_video/碰撞回应-环胸静静凝视.webm",
          "makima_video/碰撞回应-轻拂肩袖灰尘.webm",
        ],
      };
      expect(clickableAnimations(makimaVideo)).toEqual([
        "makima_video/makima_idle.webm",
        "makima_video/makima_wave.webm",
      ]);
      expect(pickHitAnimation(makimaVideo, makimaVideo.entry, () => 0.05)).toBe("makima_video/碰撞回应-歪头比枪Bang.webm");
      expect(pickHitAnimation(makimaVideo, makimaVideo.entry, () => 0.95)).toBe("makima_video/碰撞回应-轻拂肩袖灰尘.webm");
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
