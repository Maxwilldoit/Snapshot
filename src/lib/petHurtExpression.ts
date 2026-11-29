import type { PetAsset, PetLayout } from "../types";
import type { MediaBounds } from "./petSize";
import type { ContactEdge } from "./petThrowPhysics";

export type CatalogSpriteId = never;

type BuiltinHitId = "dsh-dust" | "dsh-rub";

export type PetHurtMode = "wince" | "dizzy";

const BUILTIN_HIT_PREFIX = "__builtin_hit__:";
export const DSH_DUST_ACTION_FILE = "碰撞回应-摔倒拍拍灰.webm";
export const DSH_RUB_ACTION_FILE = "碰撞回应-摔倒摸摸头.webm";
export const DSH_DUST_HIT_ENTRY = `${BUILTIN_HIT_PREFIX}${DSH_DUST_ACTION_FILE}`;
export const DSH_RUB_HIT_ENTRY = `${BUILTIN_HIT_PREFIX}${DSH_RUB_ACTION_FILE}`;
export const DSH_BUILTIN_HIT_FILES = [DSH_DUST_ACTION_FILE, DSH_RUB_ACTION_FILE] as const;
export const DSH_BUILTIN_HIT_ENTRIES = [DSH_DUST_HIT_ENTRY, DSH_RUB_HIT_ENTRY] as const;

/** 应用图标碰撞受击表情持续停留毫秒数。 */
export const HURT_EXPRESSION_MS = 1650;
/** 应用图标受击表情微颤切换间隔（ms）。 */
export const HURT_FRAME_INTERVAL_MS = 130;

interface BuiltinHurtSpriteSpec {
  id: BuiltinHitId;
  file: string;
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
  "dsh-dust": {
    id: "dsh-dust",
    file: DSH_DUST_ACTION_FILE,
    entry: DSH_DUST_HIT_ENTRY,
    width: 640,
    height: 360,
    anchorX: 319,
    anchorY: 329,
    baseWidth: 640,
    baseHeight: 360,
    durationMs: 14708,
    bounds: { left: 0.16875, top: 0.058333, width: 0.540625, height: 0.877778 },
  },
  "dsh-rub": {
    id: "dsh-rub",
    file: DSH_RUB_ACTION_FILE,
    entry: DSH_RUB_HIT_ENTRY,
    width: 640,
    height: 360,
    anchorX: 319,
    anchorY: 329,
    baseWidth: 640,
    baseHeight: 360,
    durationMs: 14500,
    bounds: { left: 0.190625, top: 0.097222, width: 0.498437, height: 0.827778 },
  },
};

const ALL_DSH_SPECS: readonly BuiltinHurtSpriteSpec[] = [
  BUILTIN_SPECS["dsh-dust"],
  BUILTIN_SPECS["dsh-rub"],
];

function resolveSpec(entry: string | null | undefined): BuiltinHurtSpriteSpec | null {
  if (!entry || !entry.startsWith(BUILTIN_HIT_PREFIX)) return null;
  const stem = entry.slice(BUILTIN_HIT_PREFIX.length).replace(/\.webm$/i, "");
  if (stem === "碰撞回应-摔倒拍拍灰" || stem === "dsh-dust") return BUILTIN_SPECS["dsh-dust"];
  if (stem === "碰撞回应-摔倒摸摸头" || stem === "dsh-rub") return BUILTIN_SPECS["dsh-rub"];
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
  if (!specs.length) return asset;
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

function missingSpecs(animations: readonly string[]): BuiltinHurtSpriteSpec[] {
  return ALL_DSH_SPECS.filter(
    (spec) =>
      !animations.some(
        (entry) =>
          !isBuiltinHurtEntry(entry) &&
          (entry === spec.file || entry.endsWith(`/${spec.file}`) || entry.endsWith(`\\${spec.file}`)),
      ),
  );
}

/** 为伴侣页动作列表补齐内置的「摔倒拍拍灰 / 摔倒摸摸头」碰撞动作；若素材包已含同名文件则不重复追加。 */
export function augmentAssetWithAdoptedHit(
  asset: PetAsset | undefined,
  behaviorId?: string | null,
): PetAsset | undefined {
  if (!asset || behaviorId !== "dsh-pet") return asset;
  return appendSpecLayout(asset, missingSpecs(asset.animations));
}

/** 为大肥鱼（dsh-pet）注入随应用打包的两版「眩晕倒地爬起（拍拍灰 / 歪头摸头）」透明碰撞视频、脚底锚点与透明包围盒。 */
export function augmentAssetWithBuiltinHurt(
  asset: PetAsset | undefined,
  behaviorId?: string | null,
): PetAsset | undefined {
  if (!asset || behaviorId !== "dsh-pet") return asset;
  return appendSpecLayout(asset, missingSpecs(asset.animations));
}
