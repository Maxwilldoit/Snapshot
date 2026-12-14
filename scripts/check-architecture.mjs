import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { parseSync } from "oxc-parser";

const LEGACY_REQUIRED_FIELDS = {
  Settings: new Set(["base_url", "model", "templates", "active_template_id", "shortcuts"]),
  SnapshotRecord: new Set(["id", "file_name", "app_name", "width", "height", "size_bytes", "created_at"]),
  SavedPrompt: new Set(["id", "title", "content", "created_at", "updated_at"]),
  ClipboardHistoryEntry: new Set(["id", "created_at", "kind", "text", "width", "height", "hash"]),
};

const RETIRED_SETTINGS_FIELDS = new Set([
  "after_capture",
  "afterCapture",
  "auto_save_local",
  "autoSaveLocal",
  "hide_after_copy",
  "hideAfterCopy",
  "clipboard_auto_clear",
  "clipboardAutoClear",
  "clipboard_history",
  "clipboardHistory",
  "index_text",
  "indexText",
]);

const REQUIRED_CI_RUNNERS = ["ubuntu-24.04", "ubuntu-22.04", "windows-latest", "macos-latest"];

function walkFiles(dir, predicate, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === "target" || entry.name === "dist" || entry.name === ".git") continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walkFiles(full, predicate, out);
    else if (predicate(full, entry.name)) out.push(full);
  }
  return out;
}

function lineOf(source, offset) {
  return source.slice(0, offset).split("\n").length;
}

function walkAst(node, visitor) {
  if (!node || typeof node !== "object") return;
  visitor(node);
  for (const value of Object.values(node)) {
    if (Array.isArray(value)) {
      for (const item of value) walkAst(item, visitor);
    } else if (value && typeof value === "object") {
      walkAst(value, visitor);
    }
  }
}

function parseRustStructFields(rustText, structName) {
  const pattern = new RegExp(`(?:pub(?:\\([^)]*\\))?\\s+)?struct\\s+${structName}\\s*\\{([\\s\\S]*?)\\n\\}`, "m");
  const match = rustText.match(pattern);
  if (!match) return null;
  const body = match[1];
  const fields = [];
  let pendingSerdeDefault = false;
  for (const rawLine of body.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("//")) continue;
    if (line.startsWith("#[")) {
      if (/\bserde\s*\([^)]*\bdefault\b/.test(line)) pendingSerdeDefault = true;
      continue;
    }
    const fieldMatch = line.match(/^(?:pub(?:\([^)]*\))?\s+)?([a-zA-Z_][a-zA-Z0-9_]*)\s*:/);
    if (fieldMatch) {
      fields.push({ name: fieldMatch[1], hasSerdeDefault: pendingSerdeDefault });
      pendingSerdeDefault = false;
    }
  }
  return fields;
}

export function auditRepository(rootDir = process.cwd()) {
  const findings = [];
  const rel = (p) => path.relative(rootDir, p).split(path.sep).join("/");

  const tsFiles = walkFiles(
    path.join(rootDir, "src"),
    (full, name) => /\.(?:ts|tsx)$/.test(name) && !/\.test\./.test(name),
  );
  const rustFiles = walkFiles(path.join(rootDir, "src-tauri", "src"), (_full, name) => name.endsWith(".rs"));

  // 1. Frontend AST checks: module boundaries, IPC invoke calls, accessible buttons, retired storage keys, clipboard row title
  const invokedCommands = new Set();
  const mainWindowLabels = new Set(["main"]);

  for (const file of tsFiles) {
    const r = rel(file);
    const source = fs.readFileSync(file, "utf8");
    const parsed = parseSync(file, source);
    if (parsed.errors.length > 0) {
      findings.push(`${r}: syntax error: ${parsed.errors[0].message}`);
      continue;
    }

    walkAst(parsed.program, (node) => {
      // Module import boundaries
      if (node.type === "ImportDeclaration" && typeof node.source?.value === "string") {
        const spec = node.source.value;
        if (spec.startsWith(".")) {
          const resolved = rel(path.resolve(path.dirname(file), spec));
          if (r.startsWith("src/lib/")) {
            if (/^src\/(?:pages|windows|components|app|hooks)(?:\/|$)/.test(resolved)) {
              findings.push(`${r}:${lineOf(source, node.start)} pure domain module cannot import UI/hook layer (${spec})`);
            }
          }
          if (r.startsWith("src/pages/") && resolved.startsWith("src/pages/")) {
            const fromBase = path.basename(r, path.extname(r));
            const toBase = path.basename(resolved, path.extname(resolved));
            const allowedInPageSection = fromBase === "PromptsPage" && toBase === "PromptLibraryPage";
            if (fromBase !== toBase && !allowedInPageSection) {
              findings.push(`${r}:${lineOf(source, node.start)} page cannot import sibling page (${spec}); extract shared logic to components/ or lib/`);
            }
          }
        } else if (spec === "@tauri-apps/api/core" && node.importKind !== "type") {
          const importsInvoke = (node.specifiers || []).some(
            (s) => s.type === "ImportSpecifier" && s.importKind !== "type" && (s.imported?.name === "invoke" || s.imported?.value === "invoke"),
          );
          if (importsInvoke && (r.startsWith("src/pages/") || r.startsWith("src/components/"))) {
            findings.push(`${r}:${lineOf(source, node.start)} pages and components must call IPC via src/lib/backend.ts rather than importing invoke directly`);
          }
        }
      }

      // IPC invoke("command") collection & retired localStorage write guard
      if (node.type === "CallExpression") {
        const callee = node.callee;
        if (callee?.type === "Identifier" && callee.name === "invoke") {
          const first = node.arguments?.[0];
          if (first?.type === "Literal" && typeof first.value === "string") {
            invokedCommands.add(first.value);
          }
        }
        if (
          callee?.type === "MemberExpression"
          && callee.object?.type === "Identifier"
          && callee.object.name === "localStorage"
          && callee.property?.type === "Identifier"
          && callee.property.name === "setItem"
        ) {
          const keyArg = node.arguments?.[0];
          if (keyArg?.type === "Literal" && keyArg.value === "snapshot-language") {
            findings.push(`${r}:${lineOf(source, node.start)} language follows system locale; do not persist snapshot-language`);
          }
        }
      }

      // Window label comparisons in src/main.tsx
      if (r === "src/main.tsx") {
        if (
          node.type === "BinaryExpression"
          && node.operator === "==="
          && node.left?.type === "Identifier"
          && node.left.name === "label"
          && node.right?.type === "Literal"
          && typeof node.right.value === "string"
        ) {
          mainWindowLabels.add(node.right.value);
        }
      }

      // Accessible button names & ClipboardRow scoped tooltip check
      if (node.type === "JSXElement" && node.openingElement?.name?.type === "JSXIdentifier" && node.openingElement.name.name === "button") {
        const attrs = node.openingElement.attributes || [];
        const hasSpread = attrs.some((a) => a.type === "JSXSpreadAttribute");
        const hasAria = attrs.some(
          (a) => a.type === "JSXAttribute" && ["aria-label", "aria-labelledby"].includes(a.name?.name),
        );
        const hasVisibleChild = (node.children || []).some((child) => {
          if (child.type === "JSXText") return child.value.trim().length > 0;
          if (child.type === "JSXExpressionContainer") return child.expression?.type !== "JSXEmptyExpression";
          if (child.type === "JSXElement") {
            const cAttrs = child.openingElement?.attributes || [];
            const ariaHidden = cAttrs.some(
              (a) =>
                a.type === "JSXAttribute"
                && a.name?.name === "aria-hidden"
                && (a.value === null || a.value?.value === "true" || a.value?.expression?.value === true),
            );
            return !ariaHidden;
          }
          return false;
        });
        if (!hasSpread && !hasAria && !hasVisibleChild) {
          findings.push(`${r}:${lineOf(source, node.start)} <button> lacks accessible name (text child, aria-label, or aria-labelledby)`);
        }

        if (r === "src/pages/ClipboardPage.tsx") {
          const classAttr = attrs.find((a) => a.type === "JSXAttribute" && a.name?.name === "className");
          const isClipMain =
            (classAttr?.value?.type === "Literal" && String(classAttr.value.value).includes("clip-main"))
            || (classAttr?.value?.type === "JSXExpressionContainer" && source.slice(classAttr.value.start, classAttr.value.end).includes("clip-main"));
          const hasTitle = attrs.some((a) => a.type === "JSXAttribute" && a.name?.name === "title");
          if (isClipMain && hasTitle) {
            findings.push(`${r}:${lineOf(source, node.start)} .clip-main row button must not set title; scope tooltips to .clip-text`);
          }
        }
      }

      // Retired Settings fields in src/types.ts
      if (r === "src/types.ts" && node.type === "TSInterfaceDeclaration" && node.id?.name === "Settings") {
        for (const prop of node.body?.body || []) {
          const name = prop.key?.name || prop.key?.value;
          if (name && RETIRED_SETTINGS_FIELDS.has(name)) {
            findings.push(`${r}:${lineOf(source, prop.start)} retired Settings flag '${name}' cannot be reintroduced`);
          }
        }
      }
    });
  }

  // 2. IPC 1:1 parity between Rust generate_handler![...] and frontend invoke(...)
  const registeredCommands = new Set();
  for (const file of rustFiles) {
    const text = fs.readFileSync(file, "utf8").split("#[cfg(test)]")[0];
    const handlerMatch = text.match(/generate_handler!\[([\s\S]*?)\]\s*\)/);
    if (!handlerMatch) continue;
    for (const rawLine of handlerMatch[1].split(/\r?\n/)) {
      const line = rawLine.trim();
      if (!line || line.startsWith("//") || line.startsWith("#[")) continue;
      const itemMatch = line.match(/([a-zA-Z_][a-zA-Z0-9_]*)\s*,?\s*$/);
      if (itemMatch) registeredCommands.add(itemMatch[1]);
    }
  }
  for (const cmd of registeredCommands) {
    if (!invokedCommands.has(cmd)) {
      findings.push(`src-tauri/src/lib.rs: dead IPC command '${cmd}' registered in generate_handler! without frontend invoke caller`);
    }
  }
  for (const cmd of invokedCommands) {
    if (!registeredCommands.has(cmd)) {
      findings.push(`src/lib/backend.ts: frontend invokes unregistered Tauri command '${cmd}'`);
    }
  }

  // 3. Window label parity & Annotate normal window level
  const tauriConfPath = path.join(rootDir, "src-tauri", "tauri.conf.json");
  const capPath = path.join(rootDir, "src-tauri", "capabilities", "default.json");
  if (fs.existsSync(tauriConfPath) && fs.existsSync(capPath)) {
    const tauriConf = JSON.parse(fs.readFileSync(tauriConfPath, "utf8"));
    const capConf = JSON.parse(fs.readFileSync(capPath, "utf8"));
    const confWindows = tauriConf.app?.windows || [];
    const confLabels = new Set(confWindows.map((w) => w.label));
    const capLabels = new Set(capConf.windows || []);

    for (const label of confLabels) {
      if (!capLabels.has(label)) findings.push(`src-tauri/capabilities/default.json: missing window label '${label}'`);
      if (!mainWindowLabels.has(label)) findings.push(`src/main.tsx: missing route branch for window label '${label}'`);
    }
    for (const label of capLabels) {
      if (!confLabels.has(label)) findings.push(`src-tauri/capabilities/default.json: retired window label '${label}' not in tauri.conf.json`);
    }
    // On-demand overlays have no startup window. Require both the native
    // label declaration and an exact entry in the overlay capability.
    const overlayPath = path.join(rootDir, "src-tauri", "src", "overlay.rs");
    const overlayCapPath = path.join(rootDir, "src-tauri", "capabilities", "overlays.json");
    const overlayLabels = new Set();
    if (fs.existsSync(overlayPath) && fs.existsSync(overlayCapPath)) {
      const overlayCaps = JSON.parse(fs.readFileSync(overlayCapPath, "utf8")).windows ?? [];
      const source = fs.readFileSync(overlayPath, "utf8").split("#[cfg(test)]")[0];
      for (const [, label] of source.matchAll(/\bconst \w+_LABEL: &str = "([^"]+)";/g)) {
        if (overlayCaps.includes(label)) overlayLabels.add(label);
      }
    }
    for (const label of mainWindowLabels) {
      if (!confLabels.has(label) && !overlayLabels.has(label)) {
        findings.push(`src/main.tsx: retired window label '${label}' absent from startup windows or registered overlays`);
      }
    }
    const annotateWin = confWindows.find((w) => w.label === "annotate");
    if (!annotateWin || annotateWin.alwaysOnTop !== false) {
      findings.push(`src-tauri/tauri.conf.json: 'annotate' window must keep alwaysOnTop: false`);
    }
  }

  // 4. Persisted user-data #[serde(default)] backward compatibility & retired Settings ban
  const schemaFiles = [
    ["src-tauri/src/settings.rs", "Settings"],
    ["src-tauri/src/snapshots.rs", "SnapshotRecord"],
    ["src-tauri/src/prompt_library.rs", "SavedPrompt"],
    ["src-tauri/src/clipboard_history.rs", "ClipboardHistoryEntry"],
  ];
  for (const [schemaRel, structName] of schemaFiles) {
    const full = path.join(rootDir, schemaRel);
    if (!fs.existsSync(full)) continue;
    const text = fs.readFileSync(full, "utf8").split("#[cfg(test)]")[0];
    const fields = parseRustStructFields(text, structName);
    if (!fields) {
      findings.push(`${schemaRel}: missing persisted struct ${structName}`);
      continue;
    }
    const baselineRequired = LEGACY_REQUIRED_FIELDS[structName];
    for (const field of fields) {
      if (structName === "Settings" && RETIRED_SETTINGS_FIELDS.has(field.name)) {
        findings.push(`${schemaRel}: retired Settings field '${field.name}' cannot be reintroduced`);
      }
      if (!baselineRequired.has(field.name) && !field.hasSerdeDefault) {
        findings.push(
          `${schemaRel}: persisted ${structName}.${field.name} must carry #[serde(default)] so existing user data files remain readable`,
        );
      }
    }
  }

  // 5. Screenshot always copies to clipboard AND saves to History (finalize_capture invariant)
  const capturePath = path.join(rootDir, "src-tauri", "src", "capture.rs");
  if (fs.existsSync(capturePath)) {
    const captureText = fs.readFileSync(capturePath, "utf8").split("#[cfg(test)]")[0];
    const fnMatch = captureText.match(/pub\(crate\)\s+fn\s+finalize_capture\s*\(([\s\S]*?)\)\s*->\s*Result<Captured,\s*String>\s*\{([\s\S]*?)\n\}/);
    if (!fnMatch) {
      findings.push(`src-tauri/src/capture.rs: missing finalize_capture pipeline`);
    } else {
      const [, params, body] = fnMatch;
      if (/\bbool\b/.test(params)) {
        findings.push(`src-tauri/src/capture.rs: finalize_capture must not accept boolean flags that skip copying or saving`);
      }
      if (!body.includes("snapshots::store_snapshot_traced")) {
        findings.push(`src-tauri/src/capture.rs: finalize_capture must save every capture to History`);
      }
      if (!body.includes("copy_snapshot_to_clipboard") || !body.includes("clipboard::copy_image")) {
        findings.push(`src-tauri/src/capture.rs: finalize_capture must always copy every capture to the clipboard`);
      }
    }
  }

  // 6. macOS custom URI scheme responder main-thread dispatch invariant
  const mediaPath = path.join(rootDir, "src-tauri", "src", "media.rs");
  if (fs.existsSync(mediaPath)) {
    const mediaText = fs.readFileSync(mediaPath, "utf8").split("#[cfg(test)]")[0];
    const handleMatch = mediaText.match(/pub\(crate\)\s+fn\s+handle\s*\([\s\S]*?\n\}/);
    const handleBody = handleMatch ? handleMatch[0] : "";
    if (!/#\[cfg\(target_os\s*=\s*"macos"\)\][\s\S]*?run_on_main_thread\s*\(\s*move\s*\|\|\s*responder\.respond\(/.test(handleBody)) {
      findings.push(`src-tauri/src/media.rs: macOS media::handle must dispatch responder.respond via app.run_on_main_thread to avoid WKURLSchemeTask stop races`);
    }
  }

  // 7. Companion scale scopes & mutual gating of autonomy hooks
  const petAutonomyPath = path.join(rootDir, "src", "hooks", "usePetAutonomy.ts");
  const petBehaviorAutonomyPath = path.join(rootDir, "src", "hooks", "usePetBehaviorAutonomy.ts");
  const petWindowPath = path.join(rootDir, "src", "windows", "PetWindow.tsx");
  const petSizePath = path.join(rootDir, "src", "lib", "petSize.ts");
  const petScalePath = path.join(rootDir, "src", "lib", "petScale.ts");
  if (!fs.existsSync(petAutonomyPath) || !fs.existsSync(petBehaviorAutonomyPath)) {
    findings.push(`src/hooks/: usePetAutonomy and usePetBehaviorAutonomy must remain separate hooks`);
  }
  if (fs.existsSync(petWindowPath)) {
    const petWin = fs.readFileSync(petWindowPath, "utf8");
    const autoCall = petWin.match(/usePetAutonomy\s*\(\s*\{([\s\S]*?)\}\s*\)/);
    const behCall = petWin.match(/usePetBehaviorAutonomy\s*\(\s*\{([\s\S]*?)\}\s*\)/);
    if (!autoCall || !/enabled\s*:\s*!behavior\b/.test(autoCall[1]) || !behCall || !/\bbehavior\b/.test(behCall[1])) {
      findings.push(`src/windows/PetWindow.tsx: usePetAutonomy and usePetBehaviorAutonomy must remain mutually gated on behavior`);
    }
  }
  if (
    !fs.existsSync(petSizePath)
    || !fs.existsSync(petScalePath)
    || !fs.readFileSync(petSizePath, "utf8").includes("export const PET_SCALE")
    || !fs.readFileSync(petScalePath, "utf8").includes("export function readPetBaseScale")
  ) {
    findings.push(`src/lib/: companion global scale (PET_SCALE) and per-asset base scale (readPetBaseScale) must retain separate scopes`);
  }

  // 8. CI four-runner matrix & toolchain sync
  const ciPath = path.join(rootDir, ".github", "workflows", "check.yml");
  const rustToolchainPath = path.join(rootDir, "rust-toolchain.toml");
  const nvmrcPath = path.join(rootDir, ".nvmrc");
  if (fs.existsSync(ciPath) && fs.existsSync(rustToolchainPath) && fs.existsSync(nvmrcPath)) {
    const ciText = fs.readFileSync(ciPath, "utf8");
    for (const runner of REQUIRED_CI_RUNNERS) {
      if (!new RegExp(`runner:\\s*${runner.replace(".", "\\.")}\\b`).test(ciText)) {
        findings.push(`.github/workflows/check.yml: required CI runner '${runner}' is missing`);
      }
    }
    const channelMatch = fs.readFileSync(rustToolchainPath, "utf8").match(/channel\s*=\s*"([^"]+)"/);
    const ciRustMatch = ciText.match(/toolchain:\s*([^\s#]+)/);
    if (channelMatch && ciRustMatch && channelMatch[1] !== ciRustMatch[1].replace(/^"|"$/g, "")) {
      findings.push(`.github/workflows/check.yml: Rust toolchain (${ciRustMatch[1]}) must match rust-toolchain.toml (${channelMatch[1]})`);
    }
    const nvmMajor = fs.readFileSync(nvmrcPath, "utf8").trim().split(".")[0];
    for (const m of ciText.matchAll(/node-version:\s*"?(\d+)/g)) {
      if (m[1] !== nvmMajor) {
        findings.push(`.github/workflows/check.yml: node-version (${m[1]}) must match .nvmrc (${nvmMajor})`);
      }
    }
  }

  // 9. Core surface CSS layout & reduced-motion invariants
  const mainCssPath = path.join(rootDir, "src", "styles", "main-window.css");
  const appCssPath = path.join(rootDir, "src", "styles", "app.css");
  const varsCssPath = path.join(rootDir, "src", "styles", "variables.css");
  if (fs.existsSync(mainCssPath)) {
    const mainCss = fs.readFileSync(mainCssPath, "utf8");
    if (!/\.mw-toolbar\s*\{[^}]*\bheight:\s*52px\b/.test(mainCss)) {
      findings.push(`src/styles/main-window.css: .mw-toolbar must keep fixed 52px height`);
    }
    if (!/\.mw-scroll\s*\{[^}]*\boverscroll-behavior:\s*none\b/.test(mainCss)) {
      findings.push(`src/styles/main-window.css: .mw-scroll must set overscroll-behavior: none`);
    }
  }
  if (fs.existsSync(appCssPath)) {
    const appCss = fs.readFileSync(appCssPath, "utf8");
    if (!/:root\[data-vt="page"\]::view-transition-old\(root\)\s*\{\s*display:\s*none;\s*\}/.test(appCss)) {
      findings.push(`src/styles/app.css: page view transitions must hide ::view-transition-old(root) to prevent macOS sidebar flash`);
    }
  }
  if (fs.existsSync(varsCssPath)) {
    const varsCss = fs.readFileSync(varsCssPath, "utf8");
    if (!/\[data-motion="reduced"\]/.test(varsCss)) {
      findings.push(`src/styles/variables.css: reduced-motion token overrides ([data-motion="reduced"]) must be preserved`);
    }
  }

  // 11. Persisting in-memory state must roll back on write failure. Writing `&self.<field>` means memory
  // was mutated first, so the write must sit in `if let Err`/`match` that restores that field.
  // (Writing a local and assigning `self.<field>` only after success is the other accepted pattern.)
  for (const file of rustFiles) {
    const text = fs.readFileSync(file, "utf8").split("#[cfg(test)]")[0];
    for (const match of text.matchAll(/write_json_atomic\(\s*&self\.\w+\s*,\s*&self\.(\w+)\s*\)/g)) {
      const field = match[1];
      const before = text.slice(Math.max(0, match.index - 40), match.index);
      const after = text.slice(match.index + match[0].length, match.index + match[0].length + 400);
      const guarded = /(?:if\s+let\s+Err\([^)]*\)\s*=|match)\s*$/.test(before);
      const restores = new RegExp(`self\\.${field}(?:\\s*=[^=]|\\.(?:insert|remove|push|truncate|clear|retain|extend)\\()`).test(after);
      if (!guarded || !restores) {
        findings.push(
          `${rel(file)}:${lineOf(text, match.index)} write_json_atomic(&self.${field}) after mutating memory must restore self.${field} on Err (or write a local and commit after success)`,
        );
      }
    }
  }

  // 12. Tauri refuses to build when the NPM packages and the Rust crate differ in major.minor.
  // check.yml never runs `tauri build`, so a one-sided bump (e.g. a Dependabot npm PR) would pass CI
  // and only break `tauri dev` and the release workflow.
  const npmLockPath = path.join(rootDir, "package-lock.json");
  const cargoLockPath = path.join(rootDir, "src-tauri", "Cargo.lock");
  if (fs.existsSync(npmLockPath) && fs.existsSync(cargoLockPath)) {
    const npmLock = JSON.parse(fs.readFileSync(npmLockPath, "utf8"));
    const crate = fs.readFileSync(cargoLockPath, "utf8").match(/\[\[package\]\]\nname = "tauri"\nversion = "(\d+\.\d+)\.\d+/);
    for (const pkg of ["@tauri-apps/api", "@tauri-apps/cli"]) {
      const version = npmLock.packages?.[`node_modules/${pkg}`]?.version;
      const majorMinor = version?.match(/^(\d+\.\d+)\./)?.[1];
      if (crate && majorMinor && majorMinor !== crate[1]) {
        findings.push(
          `package-lock.json: ${pkg} ${version} must share major.minor with the tauri crate ${crate[1]}.x in src-tauri/Cargo.lock; upgrade both together`,
        );
      }
    }
  }

  // 10. Relative markdown link integrity
  const mdFiles = walkFiles(
    rootDir,
    (full, name) =>
      name.endsWith(".md")
      && !rel(full).startsWith(".claude/")
      && !rel(full).startsWith(".workbuddy-ai/")
      && !rel(full).startsWith(".zcode/")
      && !rel(full).startsWith(".tmp-")
      && !rel(full).startsWith("Snapshot-promo-"),
  );
  for (const mdFile of mdFiles) {
    const raw = fs.readFileSync(mdFile, "utf8").replace(/```[\s\S]*?```/g, "");
    for (const match of raw.matchAll(/!?\[[^\]]*\]\(([^)]+)\)/g)) {
      const target = match[1].trim().split("#")[0].trim();
      if (!target || /^(?:https?:|mailto:|data:|conversation:|file:)/.test(target) || target.includes("{{")) continue;
      const resolved = path.resolve(path.dirname(mdFile), target);
      if (!fs.existsSync(resolved)) {
        findings.push(`${rel(mdFile)}: broken relative link '${target}'`);
      }
    }
  }

  return findings;
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  const findings = auditRepository(process.cwd());
  if (findings.length > 0) {
    for (const finding of findings) console.error(`Architecture check failed: ${finding}`);
    process.exitCode = 1;
  } else {
    console.log("Architecture, IPC contract, user-data schema, a11y, CSS, and CI invariants verified.");
  }
}
