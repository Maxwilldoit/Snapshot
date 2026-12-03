import { describe, expect, it } from "vitest";
import { entryLabel } from "./petNames";

describe("pet action labels", () => {
  it.each([
    ["makima_pixel/gifs/makima_idle.gif", "待机"],
    ["makima_pixel/gifs/makima_jump.gif", "跳跃"],
    ["makima_pixel/gifs/makima_peek.gif", "探头"],
    ["makima_pixel/gifs/makima_think.gif", "思考"],
    ["makima_pixel/gifs/makima_walk_left.gif", "向左走"],
    ["makima_pixel/gifs/makima_walk_right.gif", "向右走"],
    ["makima_pixel/gifs/makima_wave.gif", "招手"],
    ["feedback/failure.gif", "失败"],
    ["feedback/paused.gif", "已暂停"],
    ["feedback/recording.gif", "录制中"],
    ["feedback/success.gif", "成功"],
    ["makima_video/碰撞回应-歪头比枪Bang.webm", "碰撞回应-歪头比枪Bang"],
    ["makima_video/碰撞回应-食指抵唇噤声.webm", "碰撞回应-食指抵唇噤声"],
    ["makima_video/碰撞回应-轻抚额角浅叹.webm", "碰撞回应-轻抚额角浅叹"],
    ["makima_video/碰撞回应-轻撩耳畔发丝.webm", "碰撞回应-轻撩耳畔发丝"],
    ["makima_video/碰撞回应-环胸静静凝视.webm", "碰撞回应-环胸静静凝视"],
    ["makima_video/碰撞回应-轻拂肩袖灰尘.webm", "碰撞回应-轻拂肩袖灰尘"],
    ["makima_video/makima_shrine_seal.webm", "神社结印"],
    ["makima_video/makima_beckon.webm", "勾手唤来"],
    ["makima_video/makima_coffee.webm", "轻抿咖啡"],
    ["makima_video/makima_dossier.webm", "翻阅案卷"],
    ["makima_video/makima_necktie.webm", "整理领带"],
    ["makima_video/makima_lollipop.webm", "轻晃棒棒糖"],
    ["makima_video/makima_clap.webm", "轻拍鼓掌"],
    ["makima_video/makima_headpat.webm", "温柔摸头"],
    ["yamada_clerk_video/yamada_clerk_video_barcode_scan.webm", "扫码收银"],
    ["yamada_clerk_video/yamada_clerk_video_warm_can_coffee.webm", "热罐咖啡贴脸"],
    ["yamada_clerk_video/碰撞回应-轻扶头巾定神.webm", "碰撞回应-轻扶头巾定神"],
    ["yamada_video/yamada_video_black_coffee.webm", "酷饮黑咖啡"],
    ["yamada_video/yamada_video_tease_beckon.webm", "勾手眨眼"],
    ["yamada_video/碰撞回应-扶正滑落皮衣.webm", "碰撞回应-扶正滑落皮衣"],
    ["hoop_23_video/hoop_23_video_crossover.webm", "体前胯下变向"],
    ["hoop_23_video/hoop_23_video_spin_ball.webm", "指尖转球"],
    ["hoop_23_video/碰撞回应-双肘护球稳住.webm", "碰撞回应-双肘护球稳住"],
  ])("translates %s", (entry, expected) => {
    expect(entryLabel(entry)).toBe(expected);
  });

  it("keeps an unknown action name rather than inventing a translation", () => {
    expect(entryLabel("custom/unique-action.gif")).toBe("unique-action");
  });
});
