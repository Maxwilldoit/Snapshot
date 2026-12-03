/** 常见动作名的中文对照；素材包命名五花八门，命中不了就退回原名 */
const ACTION_NAMES: Record<string, string> = {
  idle: "待机",
  sleep: "打盹",
  sleeping: "打盹",
  dance: "跳舞",
  dancing: "跳舞",
  think: "思考",
  thinking: "思考",
  type: "敲键盘",
  typing: "敲键盘",
  "type-keyboard": "敲键盘",
  keyboard: "敲键盘",
  build: "搭建",
  carry: "搬运",
  cheer: "欢呼",
  crabwalk: "横着走",
  error: "报错",
  jump: "跳跃",
  "jump-happy": "开心跳",
  point: "指路",
  sweep: "打扫",
  listening: "聆听",
  listen: "聆听",
  "xmas-idle": "圣诞待机",
  xmas: "圣诞",
  greeting: "挥爪问候",
  greet: "挥爪问候",
  wave: "招手",
  snuggle: "撒娇",
  walk: "走动",
  run: "跑动",
  eat: "进食",
  work: "工作",
  happy: "开心",
  sad: "难过",
  angry: "生气",
  surprised: "惊讶",
  love: "卖萌",
  hello: "打招呼",
  bye: "告别",
  "type-laptop": "敲笔记本",
  laptop: "笔记本",
  read: "阅读",
  write: "书写",
  code: "写代码",
  coding: "写代码",
  search: "搜索",
  wait: "等待",
  waiting: "等待",
  alert: "警告",
  warning: "警告",
  failure: "失败",
  paused: "已暂停",
  recording: "录制中",
  success: "成功",
  peek: "探头",
  "walk-left": "向左走",
  "walk-right": "向右走",
  done: "完成",
  loading: "加载中",
  drag: "拖拽",
  click: "点击",
  sit: "坐下",
  stand: "站立",
  "碰撞回应-摔倒拍拍灰": "碰撞回应-摔倒拍拍灰",
  "碰撞回应-摔倒摸摸头": "碰撞回应-摔倒摸摸头",
  "碰撞回应-歪头比枪bang": "碰撞回应-歪头比枪Bang",
  "碰撞回应-食指抵唇噤声": "碰撞回应-食指抵唇噤声",
  "碰撞回应-轻抚额角浅叹": "碰撞回应-轻抚额角浅叹",
  "碰撞回应-轻撩耳畔发丝": "碰撞回应-轻撩耳畔发丝",
  "碰撞回应-环胸静静凝视": "碰撞回应-环胸静静凝视",
  "碰撞回应-轻拂肩袖灰尘": "碰撞回应-轻拂肩袖灰尘",
  "shrine-seal": "神社结印",
  beckon: "勾手唤来",
  coffee: "轻抿咖啡",
  dossier: "翻阅案卷",
  necktie: "整理领带",
  lollipop: "轻晃棒棒糖",
  clap: "轻拍鼓掌",
  headpat: "温柔摸头",
  rest: "小憩",
  "barcode-scan": "扫码收银",
  "receipt-bow": "双手递小票",
  "stock-tally": "盘点货单",
  "apron-tidy": "整理围裙",
  "warm-can-coffee": "热罐咖啡贴脸",
  "welcome-clap": "元气迎客拍手",
  "碰撞回应-轻扶头巾定神": "碰撞回应-轻扶头巾定神",
  "碰撞回应-轻拍围裙灰尘": "碰撞回应-轻拍围裙灰尘",
  "碰撞回应-揉揉发顶委屈": "碰撞回应-揉揉发顶委屈",
  "碰撞回应-慌张浅鞠躬致意": "碰撞回应-慌张浅鞠躬致意",
  crossover: "体前胯下变向",
  "spin-ball": "指尖转球",
  fadeaway: "后仰假动作",
  "behind-back": "背后绕球",
  "clutch-fist": "抱球振臂庆祝",
  "focus-wipe": "护腕擦汗",
  "碰撞回应-双肘护球稳住": "碰撞回应-双肘护球稳住",
  "碰撞回应-单手夹球掸肩": "碰撞回应-单手夹球掸肩",
  "碰撞回应-拍球定神摇头": "碰撞回应-拍球定神摇头",
  "碰撞回应-抱球活动脖颈": "碰撞回应-抱球活动脖颈",
  "cool-sigh": "仰头轻叹",
  "black-coffee": "酷饮黑咖啡",
  "earbud-groove": "单耳听歌律动",
  "jacket-collar": "拎皮衣领",
  "phone-glance": "低头看手机",
  "tease-beckon": "勾手眨眼",
  "碰撞回应-扶正滑落皮衣": "碰撞回应-扶正滑落皮衣",
  "碰撞回应-撩发轻哼瞥视": "碰撞回应-撩发轻哼瞥视",
  "碰撞回应-单手掸裙定神": "碰撞回应-单手掸裙定神",
  "碰撞回应-轻按颈环挑眉": "碰撞回应-轻按颈环挑眉",
};

type EntryLabelTranslator = (source: string) => string;

const keepSource: EntryLabelTranslator = (source) => source;

function stemOf(entry: string) {
  const clean = entry.replace(/^__builtin_hit__:/, "");
  return (clean.split("/").pop() ?? clean).replace(/\.[^.]+$/, "");
}

/** 整包共有的前缀（如 clawd-）对用户没有信息量，逐条截掉 */
export function commonPrefix(entries: string[]): string {
  const stems = entries.map(stemOf);
  if (stems.length < 2) return "";
  let prefix = stems[0];
  for (const stem of stems.slice(1)) {
    while (prefix && !stem.startsWith(prefix)) prefix = prefix.slice(0, -1);
    if (!prefix) break;
  }
  // 只在分隔符处截断，免得把 "sleep" 砍成 "sle"
  const cut = Math.max(prefix.lastIndexOf("-"), prefix.lastIndexOf("_"));
  return cut > 0 ? prefix.slice(0, cut + 1) : "";
}

/** cat/clawd-type-keyboard.gif → 敲键盘 */
export function entryLabel(entry: string, prefix = "", translate: EntryLabelTranslator = keepSource): string {
  const stem = stemOf(entry);
  const key = (prefix && stem.startsWith(prefix) ? stem.slice(prefix.length) : stem).toLowerCase();
  if (ACTION_NAMES[key]) return translate(ACTION_NAMES[key]);
  const parts = key.split(/[-_]/).filter(Boolean);
  // 素材常带角色名前缀，如 makima_walk_left；优先匹配最后几段组成的完整动作名。
  for (let start = 0; start < parts.length; start += 1) {
    const suffix = parts.slice(start).join("_");
    const label = ACTION_NAMES[suffix] ?? ACTION_NAMES[suffix.replaceAll("_", "-")];
    if (label) return translate(label);
  }
  // 单个词也能逐段翻译，但只译一半会得到「敲键盘laptop」，不如保留原名。
  if (parts.length > 1 && parts.every((part) => ACTION_NAMES[part])) {
    const labels = parts.map((part) => ACTION_NAMES[part]);
    const combined = labels.join("");
    const translated = translate(combined);
    if (translated !== combined) return translated;
    const translatedParts = labels.map(translate);
    return translatedParts.every((label, index) => label !== labels[index])
      ? translatedParts.join(" ")
      : combined;
  }
  return key || stem;
}
