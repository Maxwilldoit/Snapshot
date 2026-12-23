import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { auditRepository } from "../check-architecture.mjs";

const repoRoot = fileURLToPath(new URL("../../", import.meta.url));

function makeMinimalFixture(mutate) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "snapshot-arch-lint-"));
  const write = (relPath, content) => {
    const full = path.join(dir, relPath);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, content, "utf8");
  };

  write(".nvmrc", "22\n");
  write("rust-toolchain.toml", '[toolchain]\nchannel = "1.98.1"\n');
  write(
    ".github/workflows/check.yml",
    [
      'node-version: "22"',
      "toolchain: 1.98.1",
      "runner: ubuntu-24.04",
      "runner: ubuntu-22.04",
      "runner: windows-latest",
      "runner: macos-latest",
    ].join("\n"),
  );
  write(
    ".github/workflows/linux-packages.yml",
    [
      "jobs:",
      "  build:",
      "    strategy:",
      "      matrix:",
      "        include:",
      "          - runner: ubuntu-22.04",
      "          - runner: ubuntu-22.04-arm",
      "    steps:",
      '      - with:',
      '          node-version: "22"',
      "          toolchain: 1.98.1",
      "      - run: bash scripts/linux/check-glibc.sh src-tauri/target/release/snapshot 2.35",
      "  smoke:",
      "    strategy:",
      "      matrix:",
      "        include:",
      "          - runner: ubuntu-22.04",
      "          - runner: ubuntu-24.04",
      "    steps:",
      "      - run: bash scripts/linux/smoke-test.sh deb packages/*.deb",
      "      - run: bash scripts/linux/smoke-test.sh appimage packages/*.AppImage",
    ].join("\n"),
  );
  write(
    "src-tauri/tauri.conf.json",
    JSON.stringify({
      app: {
        windows: [
          { label: "main", alwaysOnTop: false },
          { label: "annotate", alwaysOnTop: false },
        ],
      },
    }),
  );
  write("src-tauri/capabilities/default.json", JSON.stringify({ windows: ["main", "annotate"] }));
  write("src/lib/wheelScroll.ts", "export function installWheelPace(_el: Element) { return () => {}; }\n");
  write(
    "src/main.tsx",
    [
      'import { installWheelPace } from "./lib/wheelScroll";',
      'const label = "main";',
      "const isMac = /Mac/i.test(navigator.platform || navigator.userAgent);",
      "if (!isMac) installWheelPace(document.documentElement);",
      'const w = label === "annotate" ? null : null;',
      "export default w;",
    ].join("\n"),
  );
  write(
    "src/App.tsx",
    [
      'export function App({ page }: { page: string }) {',
      "  const HistoryPage = (_p: { active: boolean }) => null;",
      "  const PromptsPage = (_p: { active: boolean }) => null;",
      "  return (",
      "    <main>",
      '      <div hidden={page !== "history"} inert={page !== "history" ? true : undefined}>',
      '        <HistoryPage active={page === "history"} />',
      "      </div>",
      '      <div hidden={page !== "prompts"} inert={page !== "prompts" ? true : undefined}>',
      '        <PromptsPage active={page === "prompts"} />',
      "      </div>",
      "    </main>",
      "  );",
      "}",
    ].join("\n"),
  );
  write("src/types.ts", "export interface Settings { baseUrl: string; }\n");
  write(
    "src/lib/backend.ts",
    'import { invoke } from "@tauri-apps/api/core";\nexport const loadSettings = () => invoke("load_settings");\n',
  );
  write("src/lib/petSize.ts", "export const PET_SCALE = { min: 30, max: 200 };\n");
  write("src/lib/petScale.ts", "export function readPetBaseScale() { return 100; }\n");
  write("src/hooks/usePetAutonomy.ts", "export function usePetAutonomy(_opts: unknown) {}\n");
  write("src/hooks/usePetBehaviorAutonomy.ts", "export function usePetBehaviorAutonomy(_opts: unknown) {}\n");
  write(
    "src/windows/PetWindow.tsx",
    [
      'import { usePetAutonomy } from "../hooks/usePetAutonomy";',
      'import { usePetBehaviorAutonomy } from "../hooks/usePetBehaviorAutonomy";',
      "export function PetWindow() {",
      "  const behavior = null;",
      "  usePetAutonomy({ enabled: !behavior });",
      "  usePetBehaviorAutonomy({ behavior });",
      '  return <button type="button" aria-label="Companion"><span aria-hidden="true" /></button>;',
      "}",
    ].join("\n"),
  );
  write(
    "src/windows/QuickMenuWindow.tsx",
    [
      'const PANEL_WIDTH = { menu: 176, windows: 280, polish: 420 };',
      "export function QuickMenuWindow() {",
      "  return <div data-w={PANEL_WIDTH.menu} />;",
      "}",
    ].join("\n"),
  );
  write(
    "src/pages/ClipboardPage.tsx",
    'export function ClipboardPage() { return <button type="button" className="clip-main">row</button>; }\n',
  );
  write(
    "src/components/PromptHistoryRow.tsx",
    [
      "export function PromptHistoryRow({ title, body }: { title: string; body: string }) {",
      "  return (",
      '    <details className="prompt-entry">',
      '      <summary className="prompt-summary">{title}</summary>',
      '      <div className="prompt-body">{body}</div>',
      "    </details>",
      "  );",
      "}",
    ].join("\n"),
  );
  write(
    "src/styles/surface.css",
    [
      'html[data-surface="app"], html[data-window="annotate"] {',
      "  --win: #ffffff; --pane: #f5f5f7; --group: #ffffff; --side: #ececee; --stage: #f5f5f7;",
      "  --text1: #1d1d1f; --text2: rgba(60,60,67,0.78); --text3: rgba(60,60,67,0.5); --text4: rgba(60,60,67,0.3);",
      "  --accent: #007aff; --sep: rgba(0,0,0,0.065); --fill: rgba(0,0,0,0.042); --btn: #ffffff; --pop: rgba(250,250,252,0.94); --red: #ff3b30;",
      "  --side-w: clamp(176px, 18.5vw, 200px);",
      "}",
      'html[data-surface="app"][data-theme="dark"], html[data-window="annotate"][data-theme="dark"] {',
      "  --win: #1e1e1e; --pane: #1e1e1e; --group: #2a2a2a; --side: #2a2a2c; --stage: #161616;",
      "  --text1: #f5f5f7; --text2: rgba(235,235,245,0.72); --text3: rgba(235,235,245,0.46); --text4: rgba(235,235,245,0.26);",
      "  --accent: #0a84ff; --sep: rgba(255,255,255,0.09); --fill: rgba(255,255,255,0.06); --btn: rgba(255,255,255,0.12); --pop: rgba(44,44,48,0.96); --red: #ff453a;",
      "}",
    ].join("\n"),
  );
  write(
    "src/styles/main-window.css",
    [
      'html[data-surface="app"] :focus-visible { outline: 3px solid var(--accent); }',
      ".mw-toolbar { height: 52px; }",
      ".mw-scroll { overscroll-behavior: none; }",
      ".traffic-lights .is-close { background: #ff5f57; }",
    ].join("\n"),
  );
  write("src/styles/library.css", ".library-list { background: var(--group); }\n");
  write(
    "src/styles/annotate.css",
    [
      ".annotate-toolbar { height: 52px; }",
      ".an-btn:focus-visible { outline: 3px solid var(--accent); }",
      ".annotate-canvas:focus-visible { outline: none; }",
    ].join("\n"),
  );
  write(
    "src/styles/quick-menu.css",
    [
      ".palette-root { padding: 12px; }",
      ".palette { background: #ffffff; }",
      ".palette-item { min-height: 32px; }",
    ].join("\n"),
  );
  write(
    "src/styles/app.css",
    ':root[data-vt="page"]::view-transition-old(root) { display: none; }\n',
  );
  write(
    "src/styles/variables.css",
    [
      ":root {",
      "  --font-sans: system-ui, sans-serif;",
      "  --font-mono: ui-monospace, monospace;",
      "  --text: 13px;",
      "  --text-small: 12px;",
      "  --text-lead: 15px;",
      "  --t-press: 100ms;",
      "  --t-fade: 180ms;",
      "  --t-open: 320ms;",
      "  --t-exit: 160ms;",
      "  --t-theme: 520ms;",
      "}",
      '[data-motion="reduced"] { --t-press: 0ms; }',
    ].join("\n"),
  );
  write(
    "src-tauri/src/lib.rs",
    "pub fn run() { builder.invoke_handler(tauri::generate_handler![settings::load_settings]); }\n",
  );
  write(
    "src-tauri/src/settings.rs",
    [
      "pub(crate) struct LaunchpadFolder {",
      "    pub(crate) id: String,",
      "    pub(crate) name: String,",
      "    pub(crate) app_ids: Vec<String>,",
      "}",
      "pub(crate) struct ShortcutBinding {",
      "    pub(crate) action: String,",
      "    pub(crate) accelerator: Option<String>,",
      "}",
      "pub(crate) struct PetPosition {",
      "    pub(crate) x: i32,",
      "    pub(crate) y: i32,",
      "    #[serde(default)]",
      "    pub(crate) display: Option<PetDisplay>,",
      "}",
      "pub(crate) struct PetDisplay {",
      "    pub(crate) name: Option<String>,",
      "    pub(crate) left: i32,",
      "    pub(crate) top: i32,",
      "    pub(crate) width: u32,",
      "    pub(crate) height: u32,",
      "}",
      "pub(crate) struct Settings {",
      "    pub(crate) base_url: String,",
      "    pub(crate) model: String,",
      "    pub(crate) templates: Vec<String>,",
      "    pub(crate) active_template_id: String,",
      "    pub(crate) shortcuts: Vec<String>,",
      "    #[serde(default)]",
      "    pub(crate) pet_scale: u32,",
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/pet.rs",
    [
      "pub(crate) struct PetAsset {",
      "    pub(crate) id: String,",
      "    pub(crate) name: String,",
      "    pub(crate) path: String,",
      "    #[serde(default)]",
      "    pub(crate) entry: String,",
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/polish.rs",
    [
      "const KEYRING_SERVICE: &str = if cfg!(debug_assertions) {",
      '    "com.appsnapshot.snapshot.dev"',
      "} else {",
      '    "com.appsnapshot.snapshot"',
      "};",
      'const KEYRING_USER: &str = "polish-api-key";',
      "pub(crate) struct PromptTemplate {",
      "    pub(crate) id: String,",
      "    pub(crate) name: String,",
      "    pub(crate) content: String,",
      "    pub(crate) builtin: bool,",
      "}",
      "fn keyring_entry() { let _ = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER); }",
    ].join("\n"),
  );
  write(
    "src-tauri/src/prompt_history.rs",
    [
      "pub(crate) struct PromptHistoryEntry {",
      "    pub(crate) id: String,",
      "    pub(crate) created_at: u64,",
      "    pub(crate) template: String,",
      "    pub(crate) original: String,",
      "    pub(crate) polished: String,",
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/recording.rs",
    [
      "pub(crate) struct RecordingRecord {",
      "    #[serde(default)]",
      "    pub(crate) managed: bool,",
      "    pub(crate) id: String,",
      "    pub(crate) file_name: String,",
      "    pub(crate) app_name: String,",
      "    pub(crate) size_bytes: u64,",
      "    pub(crate) created_at: u64,",
      "    pub(crate) app_id: Option<String>,",
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/trash.rs",
    [
      "pub(crate) struct TrashEntry {",
      "    pub(crate) id: String,",
      "    pub(crate) trashed_at: u64,",
      "    #[serde(flatten)]",
      "    pub(crate) media: String,",
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/snapshots.rs",
    [
      "pub(crate) struct SnapshotRecord {",
      "    pub(crate) id: String,",
      "    pub(crate) file_name: String,",
      "    pub(crate) app_name: String,",
      "    pub(crate) width: u32,",
      "    pub(crate) height: u32,",
      "    pub(crate) size_bytes: u64,",
      "    pub(crate) created_at: u64,",
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/prompt_library.rs",
    [
      "pub(crate) struct SavedPrompt {",
      "    pub(crate) id: String,",
      "    pub(crate) title: String,",
      "    pub(crate) content: String,",
      "    pub(crate) created_at: u64,",
      "    pub(crate) updated_at: u64,",
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/clipboard_history.rs",
    [
      "pub(crate) struct ClipboardHistoryEntry {",
      "    pub(crate) id: String,",
      "    pub(crate) created_at: u64,",
      "    pub(crate) kind: String,",
      "    pub(crate) text: String,",
      "    pub(crate) width: u32,",
      "    pub(crate) height: u32,",
      "    pub(crate) hash: String,",
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/capture.rs",
    [
      "pub(crate) fn finalize_capture(app: &AppHandle, state: &AppState) -> Result<Captured, String> {",
      "    let _ = snapshots::store_snapshot_traced(state);",
      "    let _ = clipboard_history::copy_snapshot_to_clipboard();",
      "    let _ = clipboard::copy_image();",
      '    Ok("ok".into())',
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/media.rs",
    [
      "pub(crate) fn handle() {",
      '    #[cfg(target_os = "macos")]',
      "    let _ = app.run_on_main_thread(move || responder.respond(response));",
      "}",
    ].join("\n"),
  );
  write(
    "src-tauri/src/os/macos/scroll.rs",
    [
      "unsafe fn disable_bounce_in(scroll: &NSScrollView) {",
      "    scroll.setVerticalScrollElasticity(NSScrollElasticity::None);",
      "    scroll.setHorizontalScrollElasticity(NSScrollElasticity::None);",
      "}",
    ].join("\n"),
  );

  mutate?.({ dir, write });
  return dir;
}

test("real repository passes all architecture, contract, schema, a11y, and CI checks", () => {
  assert.deepEqual(auditRepository(repoRoot), []);
});

test("minimal baseline fixture passes all Phase 1 and Phase 2 checks with zero findings", () => {
  const dir = makeMinimalFixture();
  try {
    assert.deepEqual(auditRepository(dir), []);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("on-demand overlay routes need both a native label and a matching capability", () => {
  const dir = makeMinimalFixture(({ write }) => {
    write("src/main.tsx", 'const valid = label === "annotate" || label === "unlock-pin";');
    write("src-tauri/src/overlay.rs", 'const UNLOCK_LABEL: &str = "unlock-pin";');
    write("src-tauri/capabilities/overlays.json", JSON.stringify({ windows: ["unlock-pin"] }));
  });
  try {
    const issues = () => auditRepository(dir).filter((finding) => finding.includes("unlock-pin"));
    assert.deepEqual(issues(), []);
    fs.writeFileSync(path.join(dir, "src-tauri/capabilities/overlays.json"), '{"windows":["pin-*"]}');
    assert.equal(issues().length, 1);
    fs.writeFileSync(path.join(dir, "src-tauri/capabilities/overlays.json"), '{"windows":["unlock-pin"]}');
    fs.writeFileSync(path.join(dir, "src-tauri/src/overlay.rs"), "");
    assert.equal(issues().length, 1);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("rejects new persisted struct fields without #[serde(default)] and retired Settings flags", () => {
  const dir = makeMinimalFixture(({ write }) => {
    write(
      "src-tauri/src/prompt_library.rs",
      [
        "pub(crate) struct SavedPrompt {",
        "    pub(crate) id: String,",
        "    pub(crate) title: String,",
        "    pub(crate) content: String,",
        "    pub(crate) created_at: u64,",
        "    pub(crate) updated_at: u64,",
        "    pub(crate) pinned: bool,",
        "}",
      ].join("\n"),
    );
    write("src/types.ts", "export interface Settings { baseUrl: string; afterCapture?: string; }\n");
  });
  try {
    const findings = auditRepository(dir);
    assert.ok(findings.some((f) => f.includes("SavedPrompt.pinned must carry #[serde(default)]")));
    assert.ok(findings.some((f) => f.includes("retired Settings flag 'afterCapture'")));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("rejects persisting mutated memory without rollback, accepts restore and write-then-commit", () => {
  const dir = makeMinimalFixture(({ write }) => {
    write(
      "src-tauri/src/store.rs",
      [
        "impl Store {",
        "    fn bad(&mut self) -> Result<(), String> {",
        "        self.items.push(1);",
        "        write_json_atomic(&self.path, &self.items)?;",
        "        Ok(())",
        "    }",
        "    fn restored(&mut self) -> Result<(), String> {",
        "        let before = self.items.clone();",
        "        self.items.push(1);",
        "        if let Err(error) = write_json_atomic(&self.path, &self.items) {",
        "            self.items = before;",
        "            return Err(error);",
        "        }",
        "        Ok(())",
        "    }",
        "    fn committed(&mut self) -> Result<(), String> {",
        "        let next = vec![1];",
        "        write_json_atomic(&self.path, &next)?;",
        "        self.items = next;",
        "        Ok(())",
        "    }",
        "}",
      ].join("\n"),
    );
  });
  try {
    const findings = auditRepository(dir).filter((f) => f.includes("write_json_atomic"));
    assert.equal(findings.length, 1);
    assert.match(findings[0], /store\.rs:4 .*self\.items/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("rejects Tauri NPM packages whose major.minor drifts from the Rust crate", () => {
  const lock = (api, cli) =>
    JSON.stringify({
      packages: {
        "node_modules/@tauri-apps/api": { version: api },
        "node_modules/@tauri-apps/cli": { version: cli },
      },
    });
  const cargoLock = '[[package]]\nname = "tauri"\nversion = "2.12.5"\n';
  const aligned = makeMinimalFixture(({ write }) => {
    write("package-lock.json", lock("2.12.4", "2.12.9"));
    write("src-tauri/Cargo.lock", cargoLock);
  });
  const drifted = makeMinimalFixture(({ write }) => {
    write("package-lock.json", lock("2.13.0", "2.13.0"));
    write("src-tauri/Cargo.lock", cargoLock);
  });
  try {
    assert.deepEqual(auditRepository(aligned).filter((f) => f.includes("tauri crate")), []);
    const findings = auditRepository(drifted).filter((f) => f.includes("tauri crate"));
    assert.equal(findings.length, 2);
    assert.match(findings[0], /@tauri-apps\/api 2\.13\.0 .*2\.12\.x/);
  } finally {
    fs.rmSync(aligned, { recursive: true, force: true });
    fs.rmSync(drifted, { recursive: true, force: true });
  }
});

test("rejects dead IPC commands, upward lib imports, unlabelled icon buttons, and missing CI runners", () => {
  const dir = makeMinimalFixture(({ write }) => {
    write(
      "src-tauri/src/lib.rs",
      "pub fn run() { builder.invoke_handler(tauri::generate_handler![settings::load_settings, settings::dead_cmd]); }\n",
    );
    write(
      "src/lib/bad.ts",
      'import { ClipboardPage } from "../pages/ClipboardPage";\nexport const x = ClipboardPage;\n',
    );
    write(
      "src/pages/IconOnly.tsx",
      'export function IconOnly() { return <button type="button"><svg aria-hidden="true" /></button>; }\n',
    );
    write(".github/workflows/check.yml", 'node-version: "22"\ntoolchain: 1.98.1\nrunner: ubuntu-24.04\n');
  });
  try {
    const findings = auditRepository(dir);
    assert.ok(findings.some((f) => f.includes("dead IPC command 'dead_cmd'")));
    assert.ok(findings.some((f) => f.includes("pure domain module cannot import UI/hook layer")));
    assert.ok(findings.some((f) => f.includes("<button> lacks accessible name")));
    assert.ok(findings.some((f) => f.includes("required CI runner 'macos-latest' is missing")));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("P2-SERDE-NESTED: enforces #[serde(default)] across all nested/auxiliary persisted structs and Keychain constants", () => {
  const validDir = makeMinimalFixture(({ write }) => {
    write(
      "src-tauri/src/pet.rs",
      [
        "pub(crate) struct PetAsset {",
        "    pub(crate) id: String,",
        "    pub(crate) name: String,",
        "    pub(crate) path: String,",
        "    #[serde(",
        "        default,",
        '        skip_serializing_if = "String::is_empty"',
        "    )]",
        "    pub(crate) author: String,",
        "    pub(crate) note: Option<String>,",
        "}",
      ].join("\n"),
    );
  });
  const invalidDir = makeMinimalFixture(({ write }) => {
    write(
      "src-tauri/src/pet.rs",
      "pub(crate) struct PetAsset { pub(crate) id: String, pub(crate) name: String, pub(crate) path: String, pub(crate) author: String, }\n",
    );
    write(
      "src-tauri/src/polish.rs",
      [
        'const KEYRING_SERVICE: &str = "com.example.changed";',
        'const KEYRING_USER: &str = "wrong-user";',
        "pub(crate) struct PromptTemplate {",
        "    pub(crate) id: String,",
        "    pub(crate) name: String,",
        "    pub(crate) content: String,",
        "    pub(crate) builtin: bool,",
        "    pub(crate) version: u32,",
        "}",
      ].join("\n"),
    );
    write(
      "src-tauri/src/settings.rs",
      [
        "pub(crate) struct LaunchpadFolder { pub(crate) id: String, pub(crate) name: String, pub(crate) app_ids: Vec<String>, pub(crate) pinned: bool, }",
        "pub(crate) struct ShortcutBinding { pub(crate) action: String, pub(crate) accelerator: Option<String>, pub(crate) global: bool, }",
        "pub(crate) struct PetPosition { pub(crate) x: i32, pub(crate) y: i32, pub(crate) z: i32, }",
        "pub(crate) struct PetDisplay { pub(crate) name: Option<String>, pub(crate) left: i32, pub(crate) top: i32, pub(crate) width: u32, pub(crate) height: u32, pub(crate) scale: u32, }",
        "pub(crate) struct Settings { pub(crate) base_url: String, pub(crate) model: String, pub(crate) templates: Vec<String>, pub(crate) active_template_id: String, pub(crate) shortcuts: Vec<String>, }",
      ].join("\n"),
    );
    write(
      "src-tauri/src/prompt_history.rs",
      "pub(crate) struct PromptHistoryEntry { pub(crate) id: String, pub(crate) created_at: u64, pub(crate) template: String, pub(crate) original: String, pub(crate) polished: String, pub(crate) starred: bool, }\n",
    );
    write(
      "src-tauri/src/recording.rs",
      "pub(crate) struct RecordingRecord { pub(crate) id: String, pub(crate) file_name: String, pub(crate) app_name: String, pub(crate) size_bytes: u64, pub(crate) created_at: u64, pub(crate) app_id: Option<String>, pub(crate) duration_ms: u64, }\n",
    );
    write(
      "src-tauri/src/trash.rs",
      "pub(crate) struct TrashEntry { pub(crate) id: String, pub(crate) trashed_at: u64, pub(crate) media: String, pub(crate) source_dir: String, }\n",
    );
  });
  try {
    assert.deepEqual(auditRepository(validDir), []);
    const findings = auditRepository(invalidDir);
    for (const expected of [
      "PetAsset.author must carry #[serde(default)]",
      "PromptTemplate.version must carry #[serde(default)]",
      "LaunchpadFolder.pinned must carry #[serde(default)]",
      "ShortcutBinding.global must carry #[serde(default)]",
      "PetPosition.z must carry #[serde(default)]",
      "PetDisplay.scale must carry #[serde(default)]",
      "PromptHistoryEntry.starred must carry #[serde(default)]",
      "RecordingRecord.duration_ms must carry #[serde(default)]",
      "TrashEntry.source_dir must carry #[serde(default)]",
      "Keychain identifiers KEYRING_SERVICE",
    ]) {
      assert.ok(findings.some((f) => f.includes(expected)), `missing finding for: ${expected}`);
    }
  } finally {
    fs.rmSync(validDir, { recursive: true, force: true });
    fs.rmSync(invalidDir, { recursive: true, force: true });
  }
});

test("P2-ATOMIC-JSON: accepts storage::replace_file writers and rejects raw serde_json::to_writer / fs::write JSON persistence", () => {
  const validDir = makeMinimalFixture(({ write }) => {
    write(
      "src-tauri/src/cache_store.rs",
      [
        "pub(crate) fn save_ok(path: &Path, val: &Data) -> Result<(), String> {",
        "    replace_file(path, Durability::Persistent, |out| {",
        "        serde_json::to_writer_pretty(out, val)?;",
        "        Ok(())",
        "    }).map_err(|e| e.to_string())",
        "}",
        "#[cfg(test)]",
        "mod tests {",
        "    fn test_only() { std::fs::write(p, serde_json::to_vec(&v).unwrap()).unwrap(); }",
        "}",
      ].join("\n"),
    );
  });
  const invalidDir = makeMinimalFixture(({ write }) => {
    write(
      "src-tauri/src/bad_persist.rs",
      [
        "pub(crate) fn bypass_after_replace(path: &Path, val: &Data) -> Result<(), String> {",
        "    let _ = replace_file(path, Durability::Cache, |out| out.write_all(b\"ok\"));",
        "    serde_json::to_writer(fs::File::create(path).unwrap(), val).unwrap();",
        "    fs::write(path, serde_json::to_vec_pretty(val).unwrap()).unwrap();",
        "    let payload = serde_json::to_string_pretty(val).unwrap();",
        "    std::fs::write(path, &payload).unwrap();",
        "    Ok(())",
        "}",
      ].join("\n"),
    );
  });
  try {
    assert.deepEqual(auditRepository(validDir), []);
    const findings = auditRepository(invalidDir).filter((f) => f.startsWith("src-tauri/src/bad_persist.rs:"));
    assert.equal(findings.length, 3);
    assert.ok(findings.some((f) => f.includes("bad_persist.rs:3") && f.includes("storage::replace_file")));
    assert.ok(findings.some((f) => f.includes("bad_persist.rs:4") && f.includes("non-atomic fs::write")));
    assert.ok(findings.some((f) => f.includes("bad_persist.rs:5") && f.includes("non-atomic fs::write")));
  } finally {
    fs.rmSync(validDir, { recursive: true, force: true });
    fs.rmSync(invalidDir, { recursive: true, force: true });
  }
});

test("P2-MOD-BOUNDARIES: forbids upward imports from components/hooks/app into pages/windows and direct invoke in hooks/app", () => {
  const validDir = makeMinimalFixture(({ write }) => {
    write(
      "src/hooks/useSafe.ts",
      'import type { InvokeArgs } from "@tauri-apps/api/core";\nimport { loadSettings } from "../lib/backend";\nexport const run = (_a?: InvokeArgs) => loadSettings();\n',
    );
    write("src/app/shellHelper.ts", 'import { loadSettings } from "../lib/backend";\nexport const init = () => loadSettings();\n');
    write("src/components/SafeBox.tsx", 'import { PET_SCALE } from "../lib/petSize";\nexport const SafeBox = () => <span>{PET_SCALE.min}</span>;\n');
  });
  const invalidDir = makeMinimalFixture(({ write }) => {
    write("src/components/BadComp.tsx", 'import { ClipboardPage } from "../pages/ClipboardPage";\nexport const x = ClipboardPage;\n');
    write("src/hooks/useBadPage.ts", 'import { PetWindow } from "../windows/PetWindow";\nexport const y = PetWindow;\n');
    write("src/app/badAppImport.ts", 'import { ClipboardPage } from "../pages/ClipboardPage";\nexport const z = ClipboardPage;\n');
    write("src/hooks/useDirectInvoke.ts", 'import { invoke } from "@tauri-apps/api/core";\nexport const bad = () => invoke("load_settings");\n');
    write("src/app/directInvoke.ts", 'import { invoke } from "@tauri-apps/api/core";\nexport const bad2 = () => invoke("load_settings");\n');
  });
  try {
    assert.deepEqual(auditRepository(validDir), []);
    const findings = auditRepository(invalidDir);
    assert.ok(findings.some((f) => f.includes("src/components/BadComp.tsx:1") && f.includes("cannot import upward")));
    assert.ok(findings.some((f) => f.includes("src/hooks/useBadPage.ts:1") && f.includes("cannot import upward")));
    assert.ok(findings.some((f) => f.includes("src/app/badAppImport.ts:1") && f.includes("cannot import upward")));
    assert.ok(findings.some((f) => f.includes("src/hooks/useDirectInvoke.ts:1") && f.includes("src/lib/backend.ts")));
    assert.ok(findings.some((f) => f.includes("src/app/directInvoke.ts:1") && f.includes("src/lib/backend.ts")));
  } finally {
    fs.rmSync(validDir, { recursive: true, force: true });
    fs.rmSync(invalidDir, { recursive: true, force: true });
  }
});

test("P2-CSS-TOKENS: enforces surface/variables tokens, hex-color allowlist, 52px annotate toolbar, :focus-visible, and QuickMenu dimensions", () => {
  const validDir = makeMinimalFixture(({ write }) => {
    write(
      "src/styles/main-window.css",
      [
        '/* comment with #123456 should be ignored */',
        'html[data-surface="app"] #root { background: transparent; }',
        'html[data-surface="app"] :focus-visible { outline: 3px solid var(--accent); }',
        ".mw-toolbar { height: 52px; color: #fff; }",
        ".mw-scroll { overscroll-behavior: none; }",
        ".traffic-lights .is-close { background: #ff5f57; }",
        ".traffic-lights .is-min { background: #febc2e; }",
        ".traffic-lights .is-max { background: #28c840; }",
        ".window-controls .is-close:hover { background: #c42b1c; color: #ffffff; }",
        'html[data-surface="app"]:not([data-theme="dark"]) { --side: #f3f3f5; }',
      ].join("\n"),
    );
  });
  const invalidDir = makeMinimalFixture(({ write }) => {
    write(
      "src/styles/surface.css",
      'html[data-surface="app"] { --win: #ffffff; }\nhtml[data-surface="app"][data-theme="dark"] { --win: #1e1e1e; }\n',
    );
    write(
      "src/styles/variables.css",
      ':root { --font-sans: sans-serif; --text: 14px; --t-open: 500ms; }\n[data-motion="reduced"] { --t-press: 0ms; }\n',
    );
    write(
      "src/styles/main-window.css",
      ".mw-toolbar { height: 52px; color: #3b82f6; }\n.mw-scroll { overscroll-behavior: none; }\n.clip-main:focus-visible { outline: none; }\n",
    );
    write("src/styles/library.css", ".library-card { background: #f8fafc; }\n");
    write("src/styles/annotate.css", ".annotate-toolbar { height: 44px; }\n.annotate-canvas:focus-visible { outline: none; }\n");
    write("src/styles/quick-menu.css", ".palette-root { padding: 8px; }\n.palette { background: #18181b; }\n.palette-item { min-height: 28px; }\n");
    write(
      "src/windows/QuickMenuWindow.tsx",
      'const PANEL_WIDTH = { menu: 200, windows: 280, polish: 420 };\nexport function QuickMenuWindow() { return <div data-w={PANEL_WIDTH.menu} />; }\n',
    );
  });
  try {
    assert.deepEqual(auditRepository(validDir), []);
    const findings = auditRepository(invalidDir);
    assert.ok(findings.some((f) => f.includes("surface.css: missing required light-mode surface token '--pane'")));
    assert.ok(findings.some((f) => f.includes('surface.css: missing required [data-theme="dark"] override for \'--accent\'')));
    assert.ok(findings.some((f) => f.includes("surface.css: missing responsive sidebar token '--side-w")));
    assert.ok(findings.some((f) => f.includes("variables.css: :root must preserve token '--font-mono'")));
    assert.ok(findings.some((f) => f.includes("variables.css: :root must preserve token '--text'")));
    assert.ok(findings.some((f) => f.includes("variables.css: :root must preserve token '--t-open'")));
    assert.ok(findings.some((f) => f.includes("main-window.css:1 raw hex color '#3b82f6' is not allowed")));
    assert.ok(findings.some((f) => f.includes("library.css:1 raw hex color '#f8fafc' is not allowed")));
    assert.ok(findings.some((f) => f.includes("main-window.css: must preserve visible :focus-visible outline rule")));
    assert.ok(findings.some((f) => f.includes("annotate.css: .annotate-toolbar must keep fixed 52px height")));
    assert.ok(findings.some((f) => f.includes("annotate.css: must preserve visible :focus-visible outline rule")));
    assert.ok(findings.some((f) => f.includes("quick-menu.css: .palette-root must keep 12px outer padding")));
    assert.ok(findings.some((f) => f.includes("quick-menu.css: .palette must keep #ffffff background")));
    assert.ok(findings.some((f) => f.includes("quick-menu.css: .palette-item must keep 32px min-height")));
    assert.ok(findings.some((f) => f.includes("QuickMenuWindow.tsx: PANEL_WIDTH must preserve { menu: 176, windows: 280, polish: 420 }")));
  } finally {
    fs.rmSync(validDir, { recursive: true, force: true });
    fs.rmSync(invalidDir, { recursive: true, force: true });
  }
});

test("P2-KEPT-ALIVE-AND-SCROLL: enforces kept-alive hidden+inert wrappers in App.tsx, macOS NSScrollElasticity::None, and !isMac wheel guard", () => {
  const invalidDir = makeMinimalFixture(({ write }) => {
    write(
      "src/App.tsx",
      [
        'export function App({ page }: { page: string }) {',
        "  const HistoryPage = (_p: { active: boolean }) => null;",
        "  const PromptsPage = (_p: { active: boolean }) => null;",
        "  return (",
        "    <main>",
        '      <div hidden={page !== "history"}>',
        '        <HistoryPage active={page === "history"} />',
        "      </div>",
        '      {page === "prompts" && <PromptsPage active />}',
        "    </main>",
        "  );",
        "}",
      ].join("\n"),
    );
    write(
      "src-tauri/src/os/macos/scroll.rs",
      "unsafe fn disable_bounce_in(scroll: &NSScrollView) { scroll.setVerticalScrollElasticity(NSScrollElasticity::None); }\n",
    );
    write(
      "src/main.tsx",
      [
        'import { installWheelPace } from "./lib/wheelScroll";',
        'const label = "main";',
        "const isMac = /Mac/i.test(navigator.userAgent);",
        'if (label !== "pet" || !isMac) installWheelPace(document.documentElement);',
        'const w = label === "annotate" ? null : null;',
        "export default w;",
      ].join("\n"),
    );
  });
  try {
    const findings = auditRepository(invalidDir);
    assert.ok(findings.some((f) => f.includes("src/App.tsx: <HistoryPage> must stay mounted inside a kept-alive wrapper")));
    assert.ok(findings.some((f) => f.includes("src/App.tsx: <PromptsPage> must stay mounted inside a kept-alive wrapper")));
    assert.ok(findings.some((f) => f.includes("src-tauri/src/os/macos/scroll.rs: must disable vertical and horizontal bounce")));
    assert.ok(findings.some((f) => f.includes("src/main.tsx: installWheelPace must be gated on !isMac")));
  } finally {
    fs.rmSync(invalidDir, { recursive: true, force: true });
  }
});

test("P2-LINUX-RELEASE-CI: enforces ubuntu-22.04 build floor, GLIBC 2.35 gate, 22.04+24.04 smoke matrix, and toolchain sync", () => {
  const invalidDir = makeMinimalFixture(({ write }) => {
    write(
      ".github/workflows/linux-packages.yml",
      [
        "jobs:",
        "  build:",
        "    strategy:",
        "      matrix:",
        "        include:",
        "          - runner: ubuntu-24.04",
        "          - runner: ubuntu-22.04-arm",
        "    steps:",
        "      - with:",
        '          node-version: "20"',
        "          toolchain: 1.97.0",
        "      - run: bash scripts/linux/check-glibc.sh src-tauri/target/release/snapshot 2.39",
        "  smoke:",
        "    strategy:",
        "      matrix:",
        "        include:",
        "          - runner: ubuntu-24.04",
        "    steps:",
        "      - run: bash scripts/linux/smoke-test.sh deb packages/*.deb",
      ].join("\n"),
    );
  });
  try {
    const findings = auditRepository(invalidDir).filter((f) => f.startsWith(".github/workflows/linux-packages.yml:"));
    assert.equal(findings.length, 6);
    assert.ok(findings.some((f) => f.includes("Rust toolchain (1.97.0) must match rust-toolchain.toml (1.98.1)")));
    assert.ok(findings.some((f) => f.includes("node-version (20) must match .nvmrc (22)")));
    assert.ok(findings.some((f) => f.includes("build job must target ubuntu-22.04 and ubuntu-22.04-arm floor runners")));
    assert.ok(findings.some((f) => f.includes("GLIBC 2.35 floor")));
    assert.ok(findings.some((f) => f.includes("both ubuntu-22.04 and ubuntu-24.04")));
    assert.ok(findings.some((f) => f.includes("both deb and appimage")));
  } finally {
    fs.rmSync(invalidDir, { recursive: true, force: true });
  }
});

test("P2-LOCALE-SYSTEM: rejects persisted language override fields on TS and Rust Settings", () => {
  for (const [tsField, rustField] of [
    ["language", "language"],
    ["appLanguage", "app_language"],
    ["interfaceLanguage", "interface_language"],
  ]) {
    const dir = makeMinimalFixture(({ write }) => {
      write("src/types.ts", `export interface Settings { baseUrl: string; ${tsField}?: string; }\n`);
      write(
        "src-tauri/src/settings.rs",
        [
          "pub(crate) struct LaunchpadFolder { pub(crate) id: String, pub(crate) name: String, pub(crate) app_ids: Vec<String>, }",
          "pub(crate) struct ShortcutBinding { pub(crate) action: String, pub(crate) accelerator: Option<String>, }",
          "pub(crate) struct PetPosition { pub(crate) x: i32, pub(crate) y: i32, }",
          "pub(crate) struct PetDisplay { pub(crate) name: Option<String>, pub(crate) left: i32, pub(crate) top: i32, pub(crate) width: u32, pub(crate) height: u32, }",
          "pub(crate) struct Settings {",
          "    pub(crate) base_url: String,",
          "    pub(crate) model: String,",
          "    pub(crate) templates: Vec<String>,",
          "    pub(crate) active_template_id: String,",
          "    pub(crate) shortcuts: Vec<String>,",
          "    #[serde(default)]",
          `    pub(crate) ${rustField}: String,`,
          "}",
        ].join("\n"),
      );
    });
    try {
      const findings = auditRepository(dir);
      assert.ok(findings.some((f) => f.includes(`src/types.ts:1 retired Settings flag '${tsField}'`)));
      assert.ok(findings.some((f) => f.includes(`src-tauri/src/settings.rs: retired Settings field '${rustField}'`)));
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
});

test("RFM-1: enforces readOnly over disabled on dialog text inputs/textareas and background inert/aria-hidden isolation for direct page portals", () => {
  const validDir = makeMinimalFixture(({ write }) => {
    write(
      "src/components/SampleDialog.tsx",
      [
        'import { createPortal } from "react-dom";',
        "export function SampleDialog({ busy, locked }: { busy: boolean; locked: boolean }) {",
        "  return createPortal(",
        '    <div role="dialog" aria-label="Sample">',
        '      <input className="input" readOnly={busy} />',
        '      <textarea className="input" readOnly={busy} />',
        '      <input type="range" min={1} max={10} disabled={locked} />',
        '      <button type="button" disabled={busy}>Save</button>',
        "    </div>,",
        "    document.body,",
        "  );",
        "}",
      ].join("\n"),
    );
    write(
      "src/pages/InertModalPage.tsx",
      [
        'import { createPortal } from "react-dom";',
        "export function InertModalPage({ open, busy }: { open: boolean; busy: boolean }) {",
        "  return (",
        '    <div className="mw-page" inert={open ? true : undefined}>',
        '      {open && createPortal(<div role="dialog" aria-label="Fill"><input readOnly={busy} /></div>, document.body)}',
        "    </div>",
        "  );",
        "}",
      ].join("\n"),
    );
    write(
      "src/pages/AriaHiddenModalPage.tsx",
      [
        'import { createPortal } from "react-dom";',
        "function FillDialog({ busy }: { busy: boolean }) {",
        '  return createPortal(<div role="alertdialog" aria-label="Confirm fill"><input readOnly={busy} /></div>, document.body);',
        "}",
        "export function AriaHiddenModalPage({ open, busy }: { open: boolean; busy: boolean }) {",
        "  return (",
        '    <div className="mw-page">',
        '      <div className="library-surface" aria-hidden={open || undefined}>',
        '        <div className="mw-scroll" />',
        "      </div>",
        "      {open && <FillDialog busy={busy} />}",
        "    </div>",
        "  );",
        "}",
      ].join("\n"),
    );
  });

  const invalidDir = makeMinimalFixture(({ write }) => {
    write(
      "src/components/DisabledDialogInputs.tsx",
      [
        "export function DisabledDialogInputs({ busy }: { busy: boolean }) {",
        "  return (",
        '    <div role="dialog" aria-label="Broken">',
        "      <input disabled={busy} />",
        "      <textarea disabled={busy} />",
        "    </div>",
        "  );",
        "}",
      ].join("\n"),
    );
    write(
      "src/pages/UnisolatedModalPage.tsx",
      [
        'import { createPortal } from "react-dom";',
        "export function UnisolatedModalPage({ open, rowOpen }: { open: boolean; rowOpen: boolean }) {",
        "  return (",
        '    <div className="mw-page">',
        '      <button type="button" aria-label="Add"><span aria-hidden="true">+</span></button>',
        '      <div className="clip-row-actions" aria-hidden={!rowOpen} inert={!rowOpen} />',
        '      {open && createPortal(<div role="dialog" aria-label="Leaky"><input readOnly /></div>, document.body)}',
        "    </div>",
        "  );",
        "}",
      ].join("\n"),
    );
  });

  try {
    assert.deepEqual(auditRepository(validDir), []);
    const findings = auditRepository(invalidDir);
    assert.ok(
      findings.some(
        (f) =>
          f.includes("src/components/DisabledDialogInputs.tsx:4")
          && f.includes("<input> inside role=\"dialog\"/role=\"alertdialog\" must use readOnly instead of disabled"),
      ),
    );
    assert.ok(
      findings.some(
        (f) =>
          f.includes("src/components/DisabledDialogInputs.tsx:5")
          && f.includes("<textarea> inside role=\"dialog\"/role=\"alertdialog\" must use readOnly instead of disabled"),
      ),
    );
    assert.ok(
      findings.some(
        (f) =>
          f.includes("src/pages/UnisolatedModalPage.tsx:7")
          && f.includes("must set inert or aria-hidden on its page surface"),
      ),
    );
  } finally {
    fs.rmSync(validDir, { recursive: true, force: true });
    fs.rmSync(invalidDir, { recursive: true, force: true });
  }
});

test("RFM-3: keeps PromptHistoryRow.tsx an uncontrolled native <details>/<summary> disclosure", () => {
  const validDir = makeMinimalFixture();
  const controlledOpenDir = makeMinimalFixture(({ write }) => {
    write(
      "src/components/PromptHistoryRow.tsx",
      [
        "export function PromptHistoryRow({ open }: { open: boolean }) {",
        '  return <details open={open}><summary className="prompt-summary">Item</summary></details>;',
        "}",
      ].join("\n"),
    );
  });
  const preventDefaultInlineDir = makeMinimalFixture(({ write }) => {
    write(
      "src/components/PromptHistoryRow.tsx",
      [
        "export function PromptHistoryRow() {",
        "  return (",
        "    <details>",
        '      <summary onClick={(event) => { event.preventDefault(); }}>Item</summary>',
        "    </details>",
        "  );",
        "}",
      ].join("\n"),
    );
  });
  const preventDefaultRefDir = makeMinimalFixture(({ write }) => {
    write(
      "src/components/PromptHistoryRow.tsx",
      [
        "export function PromptHistoryRow() {",
        "  const onSummaryClick = (event: { preventDefault: () => void }) => { event.preventDefault(); };",
        "  return <details><summary onClick={onSummaryClick}>Item</summary></details>;",
        "}",
      ].join("\n"),
    );
  });

  try {
    assert.deepEqual(auditRepository(validDir), []);
    assert.ok(
      auditRepository(controlledOpenDir).some(
        (f) =>
          f.includes("src/components/PromptHistoryRow.tsx:2")
          && f.includes("uncontrolled native disclosure without open="),
      ),
    );
    assert.ok(
      auditRepository(preventDefaultInlineDir).some(
        (f) =>
          f.includes("src/components/PromptHistoryRow.tsx:4")
          && f.includes("<summary> in PromptHistoryRow must not call preventDefault()"),
      ),
    );
    assert.ok(
      auditRepository(preventDefaultRefDir).some(
        (f) =>
          f.includes("src/components/PromptHistoryRow.tsx:3")
          && f.includes("<summary> in PromptHistoryRow must not call preventDefault()"),
      ),
    );
  } finally {
    fs.rmSync(validDir, { recursive: true, force: true });
    fs.rmSync(controlledOpenDir, { recursive: true, force: true });
    fs.rmSync(preventDefaultInlineDir, { recursive: true, force: true });
    fs.rmSync(preventDefaultRefDir, { recursive: true, force: true });
  }
});

test("requires immutable Actions and complete Swift/pre-release test gates", () => {
  const dir = makeMinimalFixture(({ write }) => {
    write("scripts/check.mjs", "// no Swift tests\n");
    write(".github/workflows/release.yml", "jobs:\n  version:\n    runs-on: ubuntu-24.04\n");
  });
  const workflow = path.join(dir, ".github/workflows/check.yml");
  try {
    fs.appendFileSync(workflow, "\n- uses: dtolnay/rust-toolchain@master\n");
    const invalid = auditRepository(dir);
    assert.ok(invalid.some((finding) => finding.includes("must be pinned to a full commit SHA")));
    assert.ok(invalid.some((finding) => finding.includes("release must run the complete Check workflow")));
    assert.ok(invalid.some((finding) => finding.includes("must execute the Swift recorder tests")));

    fs.writeFileSync(
      workflow,
      fs.readFileSync(workflow, "utf8").replace(
        "dtolnay/rust-toolchain@master",
        "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
      ),
    );
    fs.writeFileSync(
      path.join(dir, "scripts/check.mjs"),
      'run("swift test", "swift", ["test"]);\n',
    );
    fs.writeFileSync(
      path.join(dir, ".github/workflows/release.yml"),
      [
        "jobs:",
        "  check:",
        "    uses: ./.github/workflows/check.yml",
        "  macos:",
        "    needs: [version, check]",
        "  windows:",
        "    needs: [version, check]",
        "  linux:",
        "    needs: [version, check]",
      ].join("\n"),
    );
    const valid = auditRepository(dir).filter((finding) =>
      finding.includes("pinned") || finding.includes("Check") || finding.includes("Swift recorder"),
    );
    assert.deepEqual(valid, []);
    fs.appendFileSync(workflow, "\njobs:\n  security:\n    permissions:\n      checks: write\n      issues: write\n");
    const auditPermissions = () => auditRepository(dir).filter((finding) => finding.includes("security audit"));
    assert.equal(auditPermissions().length, 2);
    const release = path.join(dir, ".github/workflows/release.yml");
    fs.writeFileSync(release, fs.readFileSync(release, "utf8").replace(
      "  macos:", "    permissions:\n      issues: write\n      checks: write\n  macos:",
    ));
    assert.deepEqual(auditPermissions(), []);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
