import { lazy, StrictMode, Suspense } from "react";
import { createRoot } from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { applyTheme, readTheme, watchSystemTheme } from "./lib/theme";
import { suppressNativeContextMenu } from "./lib/contextMenu";
import { viewTransition, watchSystemMotion } from "./lib/motion";
import { installWheelPace } from "./lib/wheelScroll";
import { applyDocumentLanguage, I18nProvider, resolveLanguage } from "./lib/i18n";
import "./styles/variables.css";
import "./styles/base.css";

// Only load the window selected by the native label. A pin needs no gallery, pet or editor.
const App = lazy(() => import("./App").then((module) => ({ default: module.App })));
const PetWindow = import.meta.env.MODE === "lite" ? null : lazy(() => import("./windows/PetWindow").then((module) => ({ default: module.PetWindow })));
const QuickMenuWindow = lazy(() => import("./windows/QuickMenuWindow").then((module) => ({ default: module.QuickMenuWindow })));
const AnnotateWindow = lazy(() => import("./windows/AnnotateWindow").then((module) => ({ default: module.AnnotateWindow })));
const LaunchpadWindow = import.meta.env.MODE === "lite" ? null : lazy(() => import("./windows/LaunchpadWindow").then((module) => ({ default: module.LaunchpadWindow })));
const PetCatalogWindow = import.meta.env.MODE === "lite" ? null : lazy(() => import("./windows/PetCatalogWindow").then((module) => ({ default: module.PetCatalogWindow })));
const OverlayWindow = lazy(() => import("./windows/OverlayWindow"));

function mount() {
  const label = getCurrentWindow().label;
  const pin = label.startsWith("pin-") || label === "unlock-pin";
  const overlay = pin || label.startsWith("region-");
  const usesTransparentSurface = pin || label === "pet" || label === "quick-menu" || label === "launchpad";
  document.documentElement.classList.toggle("transparent-window", usesTransparentSurface);
  // 主窗口的新外观只挂在 data-window="main" 下，桌宠、快捷菜单等其它窗口不受影响
  document.documentElement.dataset.window = label;
  document.documentElement.dataset.surface = ["main", "pet-catalog"].includes(label) ? "app" : "overlay";
  document.body.classList.toggle("transparent-window", usesTransparentSurface);

  // 每个 WebView 都在首帧前应用系统颜色和完整动效，不读取旧外观偏好。
  applyDocumentLanguage(resolveLanguage());
  applyTheme(readTheme());
  // 开发时留着系统右键菜单，方便「检查元素」
  if (!import.meta.env.DEV) suppressNativeContextMenu();

  const unwatchMotion = watchSystemMotion();
  import.meta.hot?.dispose(unwatchMotion);
  const unwatchTheme = watchSystemTheme((mode) => {
    if (label === "main") viewTransition("theme", () => applyTheme(mode));
    else applyTheme(mode);
  });
  import.meta.hot?.dispose(unwatchTheme);

  // 滚轮定速：Windows / Linux 下把鼠标滚轮的大颗粒增量收成固定小步。
  // macOS 触控板和鼠标滚轮本身已有原生 120Hz 惯性滚动；挂 passive: false 的全局 wheel 监听
  // 会迫使 WKWebView 退回主线程同步滚动并误拦快速触控板滑动，造成滑动掉帧。
  const isMac = /Mac/i.test(navigator.platform || navigator.userAgent);
  if (!overlay && label !== "launchpad" && label !== "pet" && !isMac) {
    const uninstallWheel = installWheelPace(document.documentElement);
    import.meta.hot?.dispose(uninstallWheel);
  }

  const CurrentWindow =
    overlay ? OverlayWindow
    : label === "pet" && PetWindow ? PetWindow
    : label === "quick-menu" ? QuickMenuWindow
    : label === "annotate" ? AnnotateWindow
    : label === "launchpad" && LaunchpadWindow ? LaunchpadWindow
    : label === "pet-catalog" && PetCatalogWindow ? PetCatalogWindow
    : App;
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <I18nProvider>
        <Suspense fallback={null}><CurrentWindow /></Suspense>
      </I18nProvider>
    </StrictMode>,
  );
}

// 直接在浏览器里打开页面（npm run dev）时没有 Tauri 后端：先装一层假后端再挂载
if ("__TAURI_INTERNALS__" in window) {
  mount();
} else if (import.meta.env.DEV || import.meta.env.MODE !== "lite") {
  void import("./lib/preview").then(({ installPreviewBackend }) => {
    installPreviewBackend();
    mount();
  });
}
