import type { PetAsset, PetLayout } from "../types";
import type { MediaBounds } from "./petSize";
import type { ContactEdge } from "./petThrowPhysics";

export type CatalogSpriteId = "makima-pixel";

type BuiltinHitId = "dsh-dust" | "dsh-rub" | "makima-dust" | "makima-tie";

export type PetHurtMode = "wince" | "dizzy";

const BUILTIN_HIT_PREFIX = "__builtin_hit__:";
export const DSH_DUST_ACTION_FILE = "碰撞回应-摔倒拍拍灰.webm";
export const DSH_RUB_ACTION_FILE = "碰撞回应-摔倒摸摸头.webm";
export const DSH_DUST_HIT_ENTRY = `${BUILTIN_HIT_PREFIX}${DSH_DUST_ACTION_FILE}`;
export const DSH_RUB_HIT_ENTRY = `${BUILTIN_HIT_PREFIX}${DSH_RUB_ACTION_FILE}`;
export const DSH_BUILTIN_HIT_FILES = [DSH_DUST_ACTION_FILE, DSH_RUB_ACTION_FILE] as const;
export const DSH_BUILTIN_HIT_ENTRIES = [DSH_DUST_HIT_ENTRY, DSH_RUB_HIT_ENTRY] as const;

export const MAKIMA_DUST_ACTION_FILE = "碰撞回应-轻拂西裤灰尘.webm";
export const MAKIMA_TIE_ACTION_FILE = "碰撞回应-理正领带微笑.webm";
export const MAKIMA_DUST_HIT_ENTRY = `${BUILTIN_HIT_PREFIX}${MAKIMA_DUST_ACTION_FILE}`;
export const MAKIMA_TIE_HIT_ENTRY = `${BUILTIN_HIT_PREFIX}${MAKIMA_TIE_ACTION_FILE}`;

/** 应用图标碰撞受击表情持续停留毫秒数。 */
export const HURT_EXPRESSION_MS = 1650;
/** 应用图标受击表情微颤切换间隔（ms）。 */
export const HURT_FRAME_INTERVAL_MS = 130;

interface BuiltinHurtSpriteSpec {
  id: BuiltinHitId;
  file: string;
  entry: string;
  /** 视频像素尺寸（与 HTMLVideoElement.videoWidth / videoHeight 一致，供 actionBounds 校验）。 */
  width: number;
  height: number;
  /** 在角色基准画布（pet.json base）密度下的逻辑尺寸；缺省时等于 width / height。 */
  layoutWidth?: number;
  layoutHeight?: number;
  anchorX: number;
  anchorY: number;
  baseWidth: number;
  baseHeight: number;
  baseAnchorX?: number;
  baseAnchorY?: number;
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
    durationMs: 14542,
    bounds: { left: 0.15, top: 0.05, width: 0.523438, height: 0.911111 },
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
    durationMs: 14583,
    bounds: { left: 0.239063, top: 0.075, width: 0.49375, height: 0.858333 },
  },
  "makima-dust": {
    id: "makima-dust",
    file: MAKIMA_DUST_ACTION_FILE,
    entry: MAKIMA_DUST_HIT_ENTRY,
    width: 512,
    height: 592,
    layoutWidth: 297.6744,
    layoutHeight: 344.186,
    anchorX: 149.0581,
    anchorY: 320.7209,
    baseWidth: 202,
    baseHeight: 292,
    baseAnchorX: 116.5,
    baseAnchorY: 287,
    durationMs: 14750,
    bounds: { left: 0.074219, top: 0.040541, width: 0.810547, height: 0.922297 },
  },
  "makima-tie": {
    id: "makima-tie",
    file: MAKIMA_TIE_ACTION_FILE,
    entry: MAKIMA_TIE_HIT_ENTRY,
    width: 512,
    height: 592,
    layoutWidth: 297.6744,
    layoutHeight: 344.186,
    anchorX: 149.0581,
    anchorY: 320.7209,
    baseWidth: 202,
    baseHeight: 292,
    baseAnchorX: 116.5,
    baseAnchorY: 287,
    durationMs: 14750,
    bounds: { left: 0.113281, top: 0.111486, width: 0.830078, height: 0.837838 },
  },
};

const ALL_DSH_SPECS: readonly BuiltinHurtSpriteSpec[] = [
  BUILTIN_SPECS["dsh-dust"],
  BUILTIN_SPECS["dsh-rub"],
];

const ALL_MAKIMA_SPECS: readonly BuiltinHurtSpriteSpec[] = [
  BUILTIN_SPECS["makima-dust"],
  BUILTIN_SPECS["makima-tie"],
];

function resolveSpec(entry: string | null | undefined): BuiltinHurtSpriteSpec | null {
  if (!entry || !entry.startsWith(BUILTIN_HIT_PREFIX)) return null;
  const stem = entry.slice(BUILTIN_HIT_PREFIX.length).replace(/\.webm$/i, "");
  if (stem === "碰撞回应-摔倒拍拍灰" || stem === "dsh-dust") return BUILTIN_SPECS["dsh-dust"];
  if (stem === "碰撞回应-摔倒摸摸头" || stem === "dsh-rub") return BUILTIN_SPECS["dsh-rub"];
  if (stem === "碰撞回应-轻拂西裤灰尘" || stem === "makima-dust") return BUILTIN_SPECS["makima-dust"];
  if (stem === "碰撞回应-理正领带微笑" || stem === "makima-tie" || stem === "makima-pixel") return BUILTIN_SPECS["makima-tie"];
  return null;
}

/** 识别支持内置碰撞受击动画的素材库角色（当前已启用玛奇玛 · 像素 makima-pixel）。 */
export function identifyCatalogSprite(
  asset: Pick<PetAsset, "source" | "entry" | "animations"> | null | undefined,
): CatalogSpriteId | null {
  if (!asset) return null;
  const source = (asset.source ?? "").trim().toLowerCase();
  if (source.endsWith("#makima-pixel")) return "makima-pixel";
  const entries = [asset.entry, ...(asset.animations ?? [])];
  for (const item of entries) {
    if (!item) continue;
    const normalized = item.replace(/\\/g, "/").toLowerCase();
    if (normalized === "makima_pixel/gifs/makima_idle.gif" || normalized.endsWith("/makima_pixel/gifs/makima_idle.gif")) {
      return "makima-pixel";
    }
  }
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
    anchorX: first.baseAnchorX ?? first.anchorX,
    anchorY: first.baseAnchorY ?? first.anchorY,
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
          width: spec.layoutWidth ?? spec.width,
          height: spec.layoutHeight ?? spec.height,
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

function missingSpecs(
  animations: readonly string[],
  candidates: readonly BuiltinHurtSpriteSpec[],
): BuiltinHurtSpriteSpec[] {
  return candidates.filter(
    (spec) =>
      !animations.some(
        (entry) =>
          !isBuiltinHurtEntry(entry) &&
          (entry === spec.file || entry.endsWith(`/${spec.file}`) || entry.endsWith(`\\${spec.file}`)),
      ),
  );
}

function resolveBuiltinSpecs(
  asset: PetAsset | undefined,
  behaviorId?: string | null,
): readonly BuiltinHurtSpriteSpec[] | null {
  if (!asset) return null;
  if (behaviorId === "dsh-pet") return ALL_DSH_SPECS;
  if (identifyCatalogSprite(asset) === "makima-pixel") return ALL_MAKIMA_SPECS;
  return null;
}

/** 为伴侣页动作列表补齐内置的碰撞回应动作（大肥鱼 / 玛奇玛）；若素材包已含同名文件则不重复追加。 */
export function augmentAssetWithAdoptedHit(
  asset: PetAsset | undefined,
  behaviorId?: string | null,
): PetAsset | undefined {
  const specs = resolveBuiltinSpecs(asset, behaviorId);
  if (!asset || !specs) return asset;
  return appendSpecLayout(asset, missingSpecs(asset.animations, specs));
}

/** 为大肥鱼（dsh-pet）与玛奇玛（makima-pixel）注入随应用打包的双随机透明碰撞视频、脚底锚点与透明包围盒。 */
export function augmentAssetWithBuiltinHurt(
  asset: PetAsset | undefined,
  behaviorId?: string | null,
): PetAsset | undefined {
  const specs = resolveBuiltinSpecs(asset, behaviorId);
  if (!asset || !specs) return asset;
  return appendSpecLayout(asset, missingSpecs(asset.animations, specs));
}
