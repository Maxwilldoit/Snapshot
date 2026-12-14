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
  write(
    "src/main.tsx",
    'const label = "main"; const w = label === "annotate" ? null : null; export default w;\n',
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
    "src/pages/ClipboardPage.tsx",
    'export function ClipboardPage() { return <button type="button" className="clip-main">row</button>; }\n',
  );
  write(
    "src/styles/main-window.css",
    ".mw-toolbar { height: 52px; }\n.mw-scroll { overscroll-behavior: none; }\n",
  );
  write(
    "src/styles/app.css",
    ':root[data-vt="page"]::view-transition-old(root) { display: none; }\n',
  );
  write("src/styles/variables.css", '[data-motion="reduced"] { --t-press: 0ms; }\n');
  write(
    "src-tauri/src/lib.rs",
    "pub fn run() { builder.invoke_handler(tauri::generate_handler![settings::load_settings]); }\n",
  );
  write(
    "src-tauri/src/settings.rs",
    [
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

  mutate?.({ dir, write });
  return dir;
}

test("real repository passes all architecture, contract, schema, a11y, and CI checks", () => {
  assert.deepEqual(auditRepository(repoRoot), []);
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
