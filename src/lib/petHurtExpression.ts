import type { PetAsset, PetLayout } from "../types";
import type { MediaBounds } from "./petSize";
import type { ContactEdge } from "./petThrowPhysics";

export type CatalogSpriteId = never;

type BuiltinHitId = "dsh-ouch";

export type PetHurtMode = "wince" | "dizzy";

const BUILTIN_HIT_PREFIX = "__builtin_hit__:";
export const DSH_OUCH_ACTION_FILE = "碰撞回应-吃痛抚头.webm";
export const DSH_OUCH_HIT_ENTRY = `${BUILTIN_HIT_PREFIX}${DSH_OUCH_ACTION_FILE}`;

/** 应用图标碰撞受击表情持续停留毫秒数。 */
export const HURT_EXPRESSION_MS = 1650;
/** 应用图标受击表情微颤切换间隔（ms）。 */
export const HURT_FRAME_INTERVAL_MS = 130;

interface BuiltinHurtSpriteSpec {
  id: BuiltinHitId;
  entry: string;
  width: number;
  height: number;
  anchorX: number;
  anchorY: number;
  baseWidth: number;
  baseHeight: number;
  durationMs: number;
  bounds: MediaBounds;
}

const BUILTIN_SPECS: Readonly<Record<BuiltinHitId, BuiltinHurtSpriteSpec>> = {
  "dsh-ouch": {
    id: "dsh-ouch",
    entry: DSH_OUCH_HIT_ENTRY,
    width: 640,
    height: 360,
    anchorX: 319,
    anchorY: 329,
    baseWidth: 640,
    baseHeight: 360,
    durationMs: 7875,
    bounds: { left: 0.310937, top: 0.061111, width: 0.371875, height: 0.858333 },
  },
};

function resolveSpec(entry: string | null | undefined): BuiltinHurtSpriteSpec | null {
  if (!entry || !entry.startsWith(BUILTIN_HIT_PREFIX)) return null;
  const stem = entry.slice(BUILTIN_HIT_PREFIX.length).replace(/\.webm$/i, "");
  if (stem === "碰撞回应-吃痛抚头" || stem === "dsh-ouch") return BUILTIN_SPECS["dsh-ouch"];
  return null;
}

/** 当前仅对大肥鱼启用内置受击视频；素材库普通 GIF 角色暂不启用内置受击覆盖。 */
export function identifyCatalogSprite(
  _asset: Pick<PetAsset, "source" | "entry" | "animations"> | null | undefined,
): CatalogSpriteId | null {
  return null;
}

export function isBuiltinHurtEntry(entry: string | null | undefined): boolean {
  return Boolean(entry?.startsWith(BUILTIN_HIT_PREFIX));
}

export function builtinHurtDurationMs(entry: string | null | undefined): number | null {
  return resolveSpec(entry)?.durationMs ?? null;
}

/** 按碰撞方向、冲击速度与连续碰撞序号挑选紧闭忍痛（wince）或眩晕眼花（dizzy）模式。 */
export function pickPetHurtMode(edge: ContactEdge, speed: number, sequence = 0): PetHurtMode {
  if (edge === "floor" || edge === "ceiling" || speed >= 900) {
    return sequence % 3 === 1 ? "wince" : "dizzy";
  }
  return sequence % 3 === 2 ? "dizzy" : "wince";
}

function appendSpecLayout(
  asset: PetAsset,
  specs: readonly BuiltinHurtSpriteSpec[],
): PetAsset {
  let animations = asset.animations;
  for (const spec of specs) {
    if (!animations.includes(spec.entry)) animations = [...animations, spec.entry];
  }
  const first = specs[0];
  const baseLayout: PetLayout = asset.layout ?? {
    baseWidth: first.baseWidth,
    baseHeight: first.baseHeight,
    anchorX: first.anchorX,
    anchorY: first.anchorY,
    frames: [],
  };
  let frames = baseLayout.frames;
  const actionBounds = { ...asset.actionBounds };
  for (const spec of specs) {
    if (!frames.some((frame) => frame.entry === spec.entry)) {
      frames = [
        ...frames,
        {
          entry: spec.entry,
          width: spec.width,
          height: spec.height,
          anchorX: spec.anchorX,
          anchorY: spec.anchorY,
        },
      ];
    }
    actionBounds[spec.entry] = {
      width: spec.width,
      height: spec.height,
      bounds: spec.bounds,
    };
  }
  return {
    ...asset,
    animations,
    layout: { ...baseLayout, frames },
    actionBounds,
  };
}

function hasZipOuchEntry(animations: readonly string[]): boolean {
  return animations.some(
    (entry) => !isBuiltinHurtEntry(entry) && /(?:^|[\\/])碰撞回应-吃痛抚头\.webm$/i.test(entry),
  );
}

/** 为伴侣页动作列表补齐已采纳的「碰撞回应-吃痛抚头」；若素材包已含同名文件则不重复追加。 */
export function augmentAssetWithAdoptedHit(
  asset: PetAsset | undefined,
  behaviorId?: string | null,
): PetAsset | undefined {
  if (!asset || behaviorId !== "dsh-pet" || hasZipOuchEntry(asset.animations)) return asset;
  return appendSpecLayout(asset, [BUILTIN_SPECS["dsh-ouch"]]);
}

/** 为大肥鱼（dsh-pet）注入随应用打包的「撞出可爱小包并摸头」透明碰撞视频、脚底锚点与透明包围盒。 */
export function augmentAssetWithBuiltinHurt(
  asset: PetAsset | undefined,
  behaviorId?: string | null,
): PetAsset | undefined {
  if (!asset || behaviorId !== "dsh-pet" || hasZipOuchEntry(asset.animations)) return asset;
  return appendSpecLayout(asset, [BUILTIN_SPECS["dsh-ouch"]]);
}
