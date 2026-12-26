import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { parseSync } from "oxc-parser";

const LEGACY_REQUIRED_FIELDS = {
  Settings: new Set(["base_url", "model", "templates", "active_template_id", "shortcuts"]),
  SnapshotRecord: new Set(["id", "file_name", "app_name", "width", "height", "size_bytes", "created_at"]),
  SavedPrompt: new Set(["id", "title", "content", "created_at", "updated_at"]),
  ClipboardHistoryEntry: new Set(["id", "created_at", "kind", "text", "width", "height", "hash"]),
  PetAsset: new Set(["id", "name", "path"]),
  PromptTemplate: new Set(["id", "name", "content", "builtin"]),
  ShortcutBinding: new Set(["action", "accelerator"]),
  PetPosition: new Set(["x", "y"]),
  PetDisplay: new Set(["name", "left", "top", "width", "height"]),
  LaunchpadFolder: new Set(["id", "name", "app_ids"]),
  PromptHistoryEntry: new Set(["id", "created_at", "template", "original", "polished"]),
  RecordingRecord: new Set(["id", "file_name", "app_name", "size_bytes", "created_at", "app_id"]),
  TrashEntry: new Set(["id", "trashed_at", "media"]),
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
  "clipboard_history_enabled",
  "clipboardHistoryEnabled",
  "index_text",
  "indexText",
  "language",
  "app_language",
  "appLanguage",
  "interface_language",
  "interfaceLanguage",
]);

const REQUIRED_CI_RUNNERS = ["ubuntu-24.04", "ubuntu-22.04", "windows-latest", "macos-latest"];

const REQUIRED_SURFACE_COLOR_TOKENS = [
  "--win",
  "--pane",
  "--group",
  "--side",
  "--stage",
  "--text1",
  "--text2",
  "--text3",
  "--text4",
  "--accent",
  "--sep",
  "--fill",
  "--btn",
  "--pop",
  "--red",
];

const REQUIRED_VARIABLES_ROOT_TOKENS = [
  ["--font-sans", /\S/],
  ["--font-mono", /\S/],
  ["--text", /^13px$/],
  ["--text-small", /^12px$/],
  ["--text-lead", /^15px$/],
  ["--t-press", /^100ms$/],
  ["--t-fade", /^180ms$/],
  ["--t-open", /^320ms$/],
  ["--t-exit", /^160ms$/],
  ["--t-theme", /^520ms$/],
];

const ALLOWED_SURFACE_HEX_COLORS = new Set([
  "#ff5f57",
  "#febc2e",
  "#28c840",
  "#c42b1c",
  "#fff",
  "#ffffff",
  "#f3f3f5",
]);

const NON_READONLY_INPUT_TYPES = new Set([
  "range",
  "checkbox",
  "radio",
  "file",
  "color",
  "button",
  "submit",
  "reset",
  "image",
  "hidden",
]);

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

function walkAst(node, visitor, ancestors = []) {
  if (!node || typeof node !== "object") return;
  visitor(node, ancestors);
  const nextAncestors = [...ancestors, node];
  for (const value of Object.values(node)) {
    if (Array.isArray(value)) {
      for (const item of value) walkAst(item, visitor, nextAncestors);
    } else if (value && typeof value === "object") {
      walkAst(value, visitor, nextAncestors);
    }
  }
}

function hasNotIsMacConjunct(expr) {
  if (!expr || typeof expr !== "object") return false;
  if (expr.type === "ParenthesizedExpression") return hasNotIsMacConjunct(expr.expression);
  if (
    expr.type === "UnaryExpression"
    && expr.operator === "!"
    && expr.argument?.type === "Identifier"
    && expr.argument.name === "isMac"
  ) {
    return true;
  }
  if (expr.type === "LogicalExpression" && expr.operator === "&&") {
    return hasNotIsMacConjunct(expr.left) || hasNotIsMacConjunct(expr.right);
  }
  return false;
}

function getStaticJsxAttrString(openingElement, attrName) {
  const attr = (openingElement?.attributes || []).find(
    (a) => a.type === "JSXAttribute" && a.name?.name === attrName,
  );
  if (!attr?.value) return null;
  if (attr.value.type === "Literal" && typeof attr.value.value === "string") {
    return attr.value.value;
  }
  if (
    attr.value.type === "JSXExpressionContainer"
    && attr.value.expression?.type === "Literal"
    && typeof attr.value.expression.value === "string"
  ) {
    return attr.value.expression.value;
  }
  return null;
}

function isDialogJsxElement(node) {
  if (node?.type !== "JSXElement") return false;
  const role = getStaticJsxAttrString(node.openingElement, "role");
  return role === "dialog" || role === "alertdialog";
}

function jsxClassIncludesToken(openingElement, source, token) {
  const attr = (openingElement?.attributes || []).find(
    (a) => a.type === "JSXAttribute" && a.name?.name === "className",
  );
  if (!attr?.value) return false;
  const pattern = new RegExp(`(?:^|[\\s"'\`{])${token}(?:$|[\\s"'\`}])`);
  if (attr.value.type === "Literal") return pattern.test(String(attr.value.value));
  if (attr.value.type === "JSXExpressionContainer") {
    return pattern.test(source.slice(attr.value.start, attr.value.end));
  }
  return false;
}

function hasNonFalseJsxAttr(openingElement, attrName) {
  const attr = (openingElement?.attributes || []).find(
    (a) => a.type === "JSXAttribute" && a.name?.name === attrName,
  );
  if (!attr) return false;
  if (attr.value === null) return true;
  if (attr.value?.type === "Literal") return attr.value.value !== false && attr.value.value !== "false";
  if (attr.value?.type === "JSXExpressionContainer") {
    const expr = attr.value.expression;
    return !(expr?.type === "Literal" && (expr.value === false || expr.value === "false"));
  }
  return true;
}

function hasDynamicIsolationJsxAttr(openingElement, attrName) {
  const attr = (openingElement?.attributes || []).find(
    (a) => a.type === "JSXAttribute" && a.name?.name === attrName,
  );
  if (attr?.value?.type !== "JSXExpressionContainer") return false;
  const expr = attr.value.expression;
  return !(expr?.type === "Literal" && (expr.value === false || expr.value === "false"));
}

function isPreventDefaultCall(node) {
  return (
    node?.type === "CallExpression"
    && node.callee?.type === "MemberExpression"
    && node.callee.property?.type === "Identifier"
    && node.callee.property.name === "preventDefault"
  );
}

function subtreeHasPreventDefault(root) {
  let found = false;
  walkAst(root, (n) => {
    if (isPreventDefaultCall(n)) found = true;
  });
  return found;
}

function subtreeWrapsPageBody(root, source) {
  let found = false;
  walkAst(root, (n, ancs) => {
    if (found || n.type !== "JSXElement") return;
    if (ancs.some((a) => isDialogJsxElement(a)) || isDialogJsxElement(n)) return;
    const tag = n.openingElement?.name?.type === "JSXIdentifier" ? n.openingElement.name.name : null;
    if (tag === "Toolbar" || jsxClassIncludesToken(n.openingElement, source, "mw-scroll")) {
      found = true;
    }
  });
  return found;
}

function findCallSpans(rustSource, calleePattern) {
  const spans = [];
  for (const match of rustSource.matchAll(calleePattern)) {
    const openParen = match.index + match[0].length - 1;
    let depth = 1;
    let i = openParen + 1;
    while (i < rustSource.length && depth > 0) {
      const ch = rustSource[i];
      if (ch === '"') {
        i += 1;
        while (i < rustSource.length && rustSource[i] !== '"') {
          if (rustSource[i] === "\\") i += 1;
          i += 1;
        }
      } else if (ch === "(") {
        depth += 1;
      } else if (ch === ")") {
        depth -= 1;
      }
      i += 1;
    }
    if (depth === 0) spans.push([match.index, i]);
  }
  return spans;
}

function stripCssComments(css) {
  return css.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, " "));
}

function neutralizeCssNonCode(css) {
  return css.replace(/\/\*[\s\S]*?\*\/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|url\([^)]*\)/gi, (m) =>
    m.replace(/[^\n]/g, " "),
  );
}

function splitYamlJobs(yamlText) {
  const clean = yamlText
    .split(/\r?\n/)
    .map((line) => line.replace(/^\s*#.*$/, ""))
    .join("\n");
  const jobs = new Map();
  const jobHeader = /^  ([a-zA-Z0-9_-]+):\s*$/gm;
  const matches = [...clean.matchAll(jobHeader)];
  for (let i = 0; i < matches.length; i++) {
    const start = matches[i].index;
    const end = i + 1 < matches.length ? matches[i + 1].index : clean.length;
    jobs.set(matches[i][1], clean.slice(start, end));
  }
  return jobs;
}

function parseRustStructFields(rustText, structName) {
  const header = new RegExp(`\\b(?:pub(?:\\([^)]*\\))?\\s+)?struct\\s+${structName}\\s*\\{`);
  const match = header.exec(rustText);
  if (!match) return null;
  const openBrace = match.index + match[0].length - 1;
  let depth = 1;
  let idx = openBrace + 1;
  while (idx < rustText.length && depth > 0) {
    const ch = rustText[idx];
    if (ch === '"') {
      idx += 1;
      while (idx < rustText.length && rustText[idx] !== '"') {
        if (rustText[idx] === "\\") idx += 1;
        idx += 1;
      }
    } else if (ch === "{") {
      depth += 1;
    } else if (ch === "}") {
      depth -= 1;
    }
    idx += 1;
  }
  if (depth !== 0) return null;
  const body = rustText
    .slice(openBrace + 1, idx - 1)
    .replace(/\/\/.*$/gm, "")
    .replace(/\/\*[\s\S]*?\*\//g, "");

  // Split top-level struct items on commas outside [...], <...>, (...)
  const items = [];
  let start = 0;
  let angle = 0;
  let bracket = 0;
  let paren = 0;
  for (let i = 0; i < body.length; i++) {
    const ch = body[i];
    if (ch === '"') {
      i += 1;
      while (i < body.length && body[i] !== '"') {
        if (body[i] === "\\") i += 1;
        i += 1;
      }
    } else if (ch === "[") bracket += 1;
    else if (ch === "]") bracket = Math.max(0, bracket - 1);
    else if (ch === "(") paren += 1;
    else if (ch === ")") paren = Math.max(0, paren - 1);
    else if (ch === "<" && bracket === 0 && paren === 0) angle += 1;
    else if (ch === ">" && bracket === 0 && paren === 0) angle = Math.max(0, angle - 1);
    else if (ch === "," && bracket === 0 && paren === 0 && angle === 0) {
      items.push(body.slice(start, i));
      start = i + 1;
    }
  }
  items.push(body.slice(start));

  const fields = [];
  for (const rawItem of items) {
    let rest = rawItem.trim();
    if (!rest) continue;
    let hasSerdeDefault = false;
    while (rest.startsWith("#[")) {
      let bDepth = 0;
      let end = 0;
      while (end < rest.length) {
        if (rest[end] === "[") bDepth += 1;
        else if (rest[end] === "]") {
          bDepth -= 1;
          if (bDepth === 0) {
            end += 1;
            break;
          }
        }
        end += 1;
      }
      const attr = rest.slice(0, end);
      if (/\bserde\s*\([\s\S]*?\bdefault\b/.test(attr)) hasSerdeDefault = true;
      rest = rest.slice(end).trim();
    }
    const fieldMatch = rest.match(/^(?:pub(?:\([^)]*\))?\s+)?([a-zA-Z_][a-zA-Z0-9_]*)\s*:\s*([\s\S]+)$/);
    if (fieldMatch) {
      const rawType = fieldMatch[2].trim();
      fields.push({
        name: fieldMatch[1],
        hasSerdeDefault,
        isOption: /^(?:std::option::)?Option\s*</.test(rawType),
      });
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

    const checkModuleSpecifier = (spec, startOffset, isTypeOnly = false, importedInvoke = false) => {
      if (spec.startsWith(".")) {
        const resolved = rel(path.resolve(path.dirname(file), spec));
        if (r.startsWith("src/lib/")) {
          if (/^src\/(?:pages|windows|components|app|hooks)(?:\/|$)/.test(resolved)) {
            findings.push(`${r}:${lineOf(source, startOffset)} pure domain module cannot import UI/hook layer (${spec})`);
          }
        }
        if (/^src\/(?:components|hooks|app)\//.test(r)) {
          if (/^src\/(?:pages|windows)(?:\/|$)/.test(resolved)) {
            findings.push(
              `${r}:${lineOf(source, startOffset)} shared components/hooks/app module cannot import upward from pages/ or windows/ (${spec})`,
            );
          }
        }
        if (r.startsWith("src/pages/") && resolved.startsWith("src/pages/")) {
          const fromBase = path.basename(r, path.extname(r));
          const toBase = path.basename(resolved, path.extname(resolved));
          const allowedInPageSection = fromBase === "PromptsPage" && toBase === "PromptLibraryPage";
          if (fromBase !== toBase && !allowedInPageSection) {
            findings.push(`${r}:${lineOf(source, startOffset)} page cannot import sibling page (${spec}); extract shared logic to components/ or lib/`);
          }
        }
      } else if (spec === "@tauri-apps/api/core" && !isTypeOnly && importedInvoke) {
        if (/^src\/(?:pages|components|hooks|app)\//.test(r)) {
          findings.push(
            `${r}:${lineOf(source, startOffset)} pages, components, hooks, and app modules must call IPC via src/lib/backend.ts rather than importing invoke directly`,
          );
        }
      }
    };

    const appKeptAlive = { HistoryPage: false, PromptsPage: false };
    let mainHasIsMacRegex = false;
    let mainWheelCalls = 0;
    let mainUnguardedWheelCalls = 0;
    const isPageFile = /^src\/pages\/[^/]+\.tsx$/.test(r);
    let pageCreatePortalOffset = null;
    let pageDialogJsxOffset = null;
    let pageHasSurfaceIsolation = false;
    let promptHistoryDetailsCount = 0;
    let promptHistorySummaryCount = 0;
    const promptHistoryPreventDefaultFns = new Set();
    const promptHistorySummaryHandlerRefs = [];
    const reportedSummaryPreventLines = new Set();

    walkAst(parsed.program, (node, ancestors) => {
      // Module import boundaries
      if (
        (node.type === "ImportDeclaration" || node.type === "ExportNamedDeclaration" || node.type === "ExportAllDeclaration")
        && typeof node.source?.value === "string"
      ) {
        const spec = node.source.value;
        const isTypeOnly = node.importKind === "type" || node.exportKind === "type";
        const importsInvoke =
          node.type === "ExportAllDeclaration"
          || (node.specifiers || []).some(
            (s) =>
              (s.type === "ImportSpecifier"
                && s.importKind !== "type"
                && (s.imported?.name === "invoke" || s.imported?.value === "invoke"))
              || (s.type === "ExportSpecifier"
                && s.exportKind !== "type"
                && (s.local?.name === "invoke" || s.local?.value === "invoke"))
              || s.type === "ImportNamespaceSpecifier",
          );
        checkModuleSpecifier(spec, node.start, isTypeOnly, importsInvoke);
      } else if (node.type === "ImportExpression" && node.source?.type === "Literal" && typeof node.source.value === "string") {
        checkModuleSpecifier(node.source.value, node.start, false, true);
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
        if (
          isPageFile
          && pageCreatePortalOffset === null
          && ((callee?.type === "Identifier" && callee.name === "createPortal")
            || (callee?.type === "MemberExpression"
              && callee.property?.type === "Identifier"
              && callee.property.name === "createPortal"))
        ) {
          pageCreatePortalOffset = node.start;
        }
      }

      // RFM-1: Dialog text-control focus retention (readOnly vs disabled) & page background surface isolation
      if (node.type === "JSXElement") {
        if (isPageFile && isDialogJsxElement(node) && pageDialogJsxOffset === null) {
          pageDialogJsxOffset = node.start;
        }
        if (
          isPageFile
          && !pageHasSurfaceIsolation
          && !isDialogJsxElement(node)
          && !ancestors.some((anc) => isDialogJsxElement(anc))
          && (hasDynamicIsolationJsxAttr(node.openingElement, "inert")
            || hasDynamicIsolationJsxAttr(node.openingElement, "aria-hidden"))
          && (jsxClassIncludesToken(node.openingElement, source, "mw-page") || subtreeWrapsPageBody(node, source))
        ) {
          pageHasSurfaceIsolation = true;
        }

        if (node.openingElement?.name?.type === "JSXIdentifier") {
          const tag = node.openingElement.name.name;
          if ((tag === "input" || tag === "textarea") && ancestors.some((anc) => isDialogJsxElement(anc))) {
            const inputType = tag === "input" ? getStaticJsxAttrString(node.openingElement, "type")?.toLowerCase() : null;
            const supportsReadOnly = tag === "textarea" || !inputType || !NON_READONLY_INPUT_TYPES.has(inputType);
            if (supportsReadOnly && hasNonFalseJsxAttr(node.openingElement, "disabled")) {
              const disabledAttr = (node.openingElement.attributes || []).find(
                (a) => a.type === "JSXAttribute" && a.name?.name === "disabled",
              );
              findings.push(
                `${r}:${lineOf(source, (disabledAttr ?? node).start)} <${tag}> inside role="dialog"/role="alertdialog" must use readOnly instead of disabled so failed Enter submits do not drop focus`,
              );
            }
          }
        }
      }

      // RFM-3: PromptHistoryRow.tsx native uncontrolled <details>/<summary> disclosure invariant
      if (r === "src/components/PromptHistoryRow.tsx") {
        if (node.type === "FunctionDeclaration" && node.id?.name && node.body && subtreeHasPreventDefault(node.body)) {
          promptHistoryPreventDefaultFns.add(node.id.name);
        }
        if (
          node.type === "VariableDeclarator"
          && node.id?.type === "Identifier"
          && node.init
          && subtreeHasPreventDefault(node.init)
        ) {
          promptHistoryPreventDefaultFns.add(node.id.name);
        }
        if (node.type === "JSXElement" && node.openingElement?.name?.type === "JSXIdentifier") {
          const tag = node.openingElement.name.name;
          if (tag === "details") {
            promptHistoryDetailsCount += 1;
            for (const attr of node.openingElement.attributes || []) {
              if (attr.type === "JSXAttribute" && attr.name?.name === "open") {
                findings.push(
                  `${r}:${lineOf(source, attr.start)} <details> in PromptHistoryRow must remain an uncontrolled native disclosure without open=`,
                );
              } else if (attr.type === "JSXSpreadAttribute") {
                findings.push(
                  `${r}:${lineOf(source, attr.start)} <details> in PromptHistoryRow must remain an uncontrolled native disclosure without spread props`,
                );
              }
            }
          } else if (tag === "summary") {
            promptHistorySummaryCount += 1;
            for (const attr of node.openingElement.attributes || []) {
              walkAst(attr, (sub) => {
                if (isPreventDefaultCall(sub)) {
                  const line = lineOf(source, sub.start);
                  if (!reportedSummaryPreventLines.has(line)) {
                    reportedSummaryPreventLines.add(line);
                    findings.push(
                      `${r}:${line} <summary> in PromptHistoryRow must not call preventDefault(); keep native <details> toggle behavior`,
                    );
                  }
                }
              });
              if (
                attr.type === "JSXAttribute"
                && /^on[A-Z]/.test(attr.name?.name || "")
                && attr.value?.type === "JSXExpressionContainer"
              ) {
                walkAst(attr.value.expression, (sub) => {
                  if (sub.type === "Identifier") {
                    promptHistorySummaryHandlerRefs.push({ name: sub.name, start: attr.start });
                  }
                });
              }
            }
          }
        }
      }

      // Window label comparisons & !isMac wheel-pacing guard in src/main.tsx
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
        if (node.type === "VariableDeclarator" && node.id?.type === "Identifier" && node.id.name === "isMac" && node.init) {
          const initSrc = source.slice(node.init.start, node.init.end);
          if (/\/Mac\/i\.test\b/.test(initSrc)) mainHasIsMacRegex = true;
        }
        if (node.type === "CallExpression" && node.callee?.type === "Identifier" && node.callee.name === "installWheelPace") {
          mainWheelCalls += 1;
          const guardedByNotIsMac = ancestors.some((anc, idx) => {
            const child = ancestors[idx + 1] ?? node;
            if (anc.type === "IfStatement" && anc.consequent === child && anc.test) {
              return hasNotIsMacConjunct(anc.test);
            }
            if (anc.type === "LogicalExpression" && anc.operator === "&&" && anc.right === child && anc.left) {
              return hasNotIsMacConjunct(anc.left);
            }
            return false;
          });
          if (!guardedByNotIsMac) mainUnguardedWheelCalls += 1;
        }
      }

      // Kept-alive HistoryPage & PromptsPage mounting invariants in src/App.tsx
      if (r === "src/App.tsx" && node.type === "JSXElement" && node.openingElement?.name?.type === "JSXIdentifier") {
        const tag = node.openingElement.name.name;
        if (tag === "HistoryPage" || tag === "PromptsPage") {
          const pageKey = tag === "HistoryPage" ? "history" : "prompts";
          const inactivePattern = new RegExp(`!==\\s*["']${pageKey}["']|["']${pageKey}["']\\s*!==`);
          const conditionallyUnmounted = ancestors.some((anc, idx) => {
            const child = ancestors[idx + 1] ?? node;
            if (anc.type === "LogicalExpression" && anc.right === child && anc.left) {
              return source.slice(anc.left.start, anc.left.end).includes(`"${pageKey}"`);
            }
            if (anc.type === "ConditionalExpression" && (anc.consequent === child || anc.alternate === child) && anc.test) {
              return source.slice(anc.test.start, anc.test.end).includes(`"${pageKey}"`);
            }
            return false;
          });
          const hasKeptAliveWrapper = ancestors.some((anc) => {
            if (anc.type !== "JSXElement") return false;
            const attrs = anc.openingElement?.attributes || [];
            const hasAttrForInactivePage = (attrName) =>
              attrs.some(
                (a) =>
                  a.type === "JSXAttribute"
                  && a.name?.name === attrName
                  && a.value
                  && inactivePattern.test(source.slice(a.value.start, a.value.end)),
              );
            return hasAttrForInactivePage("hidden") && hasAttrForInactivePage("inert");
          });
          if (!conditionallyUnmounted && hasKeptAliveWrapper) {
            appKeptAlive[tag] = true;
          }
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
      if (
        r === "src/types.ts"
        && ((node.type === "TSInterfaceDeclaration" && node.id?.name === "Settings")
          || (node.type === "TSTypeAliasDeclaration" && node.id?.name === "Settings"))
      ) {
        const members = node.body?.body || node.typeAnnotation?.members || [];
        for (const prop of members) {
          const name = prop.key?.name || prop.key?.value;
          if (name && RETIRED_SETTINGS_FIELDS.has(name)) {
            findings.push(`${r}:${lineOf(source, prop.start)} retired Settings flag '${name}' cannot be reintroduced`);
          }
        }
      }
    });

    if (r === "src/App.tsx") {
      for (const comp of ["HistoryPage", "PromptsPage"]) {
        if (!appKeptAlive[comp]) {
          findings.push(`src/App.tsx: <${comp}> must stay mounted inside a kept-alive wrapper carrying both hidden and inert when inactive`);
        }
      }
    }
    if (r === "src/main.tsx" && (source.includes("installWheelPace") || fs.existsSync(path.join(rootDir, "src", "lib", "wheelScroll.ts")))) {
      if (!mainHasIsMacRegex || mainWheelCalls === 0 || mainUnguardedWheelCalls > 0) {
        findings.push(`src/main.tsx: installWheelPace must be gated on !isMac (/Mac/i) so macOS retains native 120Hz scrolling`);
      }
    }
    if (isPageFile && pageCreatePortalOffset !== null && pageDialogJsxOffset !== null && !pageHasSurfaceIsolation) {
      findings.push(
        `${r}:${lineOf(source, pageDialogJsxOffset)} page rendering a portaled role="dialog"/role="alertdialog" via createPortal directly must set inert or aria-hidden on its page surface`,
      );
    }
    if (r === "src/components/PromptHistoryRow.tsx") {
      for (const ref of promptHistorySummaryHandlerRefs) {
        if (promptHistoryPreventDefaultFns.has(ref.name)) {
          const line = lineOf(source, ref.start);
          if (!reportedSummaryPreventLines.has(line)) {
            reportedSummaryPreventLines.add(line);
            findings.push(
              `${r}:${line} <summary> in PromptHistoryRow must not call preventDefault(); keep native <details> toggle behavior`,
            );
          }
        }
      }
      if (promptHistoryDetailsCount === 0 || promptHistorySummaryCount === 0) {
        findings.push(`src/components/PromptHistoryRow.tsx: must render an uncontrolled native <details>/<summary> disclosure`);
      }
    }
  }

  const promptHistoryRowPath = path.join(rootDir, "src", "components", "PromptHistoryRow.tsx");
  if (!fs.existsSync(promptHistoryRowPath)) {
    findings.push(`src/components/PromptHistoryRow.tsx: missing native <details>/<summary> prompt history disclosure component`);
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

  // 4. Persisted user-data #[serde(default)] backward compatibility, Keychain constants & retired Settings ban
  const schemaFiles = [
    ["src-tauri/src/settings.rs", "Settings"],
    ["src-tauri/src/settings.rs", "ShortcutBinding"],
    ["src-tauri/src/settings.rs", "PetPosition"],
    ["src-tauri/src/settings.rs", "PetDisplay"],
    ["src-tauri/src/settings.rs", "LaunchpadFolder"],
    ["src-tauri/src/snapshots.rs", "SnapshotRecord"],
    ["src-tauri/src/prompt_library.rs", "SavedPrompt"],
    ["src-tauri/src/clipboard_history.rs", "ClipboardHistoryEntry"],
    ["src-tauri/src/pet.rs", "PetAsset"],
    ["src-tauri/src/polish.rs", "PromptTemplate"],
    ["src-tauri/src/prompt_history.rs", "PromptHistoryEntry"],
    ["src-tauri/src/recording.rs", "RecordingRecord"],
    ["src-tauri/src/trash.rs", "TrashEntry"],
  ];
  for (const [schemaRel, structName] of schemaFiles) {
    const full = path.join(rootDir, schemaRel);
    if (!fs.existsSync(full)) {
      findings.push(`${schemaRel}: missing persisted schema file for ${structName}`);
      continue;
    }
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
      if (!baselineRequired.has(field.name) && !field.hasSerdeDefault && !field.isOption) {
        findings.push(
          `${schemaRel}: persisted ${structName}.${field.name} must carry #[serde(default)] so existing user data files remain readable`,
        );
      }
    }
  }
  const polishPath = path.join(rootDir, "src-tauri", "src", "polish.rs");
  if (!fs.existsSync(polishPath)) {
    findings.push(`src-tauri/src/polish.rs: missing Keychain credential module`);
  } else {
    const polishText = fs.readFileSync(polishPath, "utf8").split("#[cfg(test)]")[0];
    const hasService =
      /const\s+KEYRING_SERVICE\s*:\s*&str\s*=\s*if\s+cfg!\s*\(\s*debug_assertions\s*\)\s*\{\s*"com\.appsnapshot\.snapshot\.dev"\s*\}\s*else\s*\{\s*"com\.appsnapshot\.snapshot"\s*\}\s*;/.test(
        polishText,
      );
    const hasUser = /const\s+KEYRING_USER\s*:\s*&str\s*=\s*"polish-api-key"\s*;/.test(polishText);
    const usesEntry = /keyring::Entry::new\s*\(\s*KEYRING_SERVICE\s*,\s*KEYRING_USER\s*\)/.test(polishText);
    if (!hasService || !hasUser || !usesEntry) {
      findings.push(
        `src-tauri/src/polish.rs: Keychain identifiers KEYRING_SERVICE ('com.appsnapshot.snapshot' / 'com.appsnapshot.snapshot.dev') and KEYRING_USER ('polish-api-key') must remain unchanged`,
      );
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

  // 6. macOS custom URI scheme responder main-thread dispatch & WKWebView scroll-bounce invariants
  const mediaPath = path.join(rootDir, "src-tauri", "src", "media.rs");
  if (fs.existsSync(mediaPath)) {
    const mediaText = fs.readFileSync(mediaPath, "utf8").split("#[cfg(test)]")[0];
    const handleMatch = mediaText.match(/pub\(crate\)\s+fn\s+handle\s*\([\s\S]*?\n\}/);
    const handleBody = handleMatch ? handleMatch[0] : "";
    if (!/#\[cfg\(target_os\s*=\s*"macos"\)\][\s\S]*?run_on_main_thread\s*\(\s*move\s*\|\|\s*responder\.respond\(/.test(handleBody)) {
      findings.push(`src-tauri/src/media.rs: macOS media::handle must dispatch responder.respond via app.run_on_main_thread to avoid WKURLSchemeTask stop races`);
    }
  }
  const macScrollPath = path.join(rootDir, "src-tauri", "src", "os", "macos", "scroll.rs");
  if (!fs.existsSync(macScrollPath)) {
    findings.push(`src-tauri/src/os/macos/scroll.rs: missing macOS scroll bounce adapter`);
  } else {
    const scrollText = fs
      .readFileSync(macScrollPath, "utf8")
      .split("#[cfg(test)]")[0]
      .replace(/\/\/.*$/gm, "")
      .replace(/\/\*[\s\S]*?\*\//g, "");
    const disablesVertical = /setVerticalScrollElasticity\s*\(\s*NSScrollElasticity::None\s*\)/.test(scrollText);
    const disablesHorizontal = /setHorizontalScrollElasticity\s*\(\s*NSScrollElasticity::None\s*\)/.test(scrollText);
    if (!disablesVertical || !disablesHorizontal) {
      findings.push(`src-tauri/src/os/macos/scroll.rs: must disable vertical and horizontal bounce via NSScrollElasticity::None`);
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

  // 8. CI four-runner matrix, Linux release packaging floor/smoke gates & toolchain sync
  const ciPath = path.join(rootDir, ".github", "workflows", "check.yml");
  const linuxPkgPath = path.join(rootDir, ".github", "workflows", "linux-packages.yml");
  const rustToolchainPath = path.join(rootDir, "rust-toolchain.toml");
  const nvmrcPath = path.join(rootDir, ".nvmrc");
  if (fs.existsSync(rustToolchainPath) && fs.existsSync(nvmrcPath)) {
    const channelMatch = fs.readFileSync(rustToolchainPath, "utf8").match(/channel\s*=\s*"([^"]+)"/);
    const nvmMajor = fs.readFileSync(nvmrcPath, "utf8").trim().split(".")[0];

    if (fs.existsSync(ciPath)) {
      const ciText = fs.readFileSync(ciPath, "utf8");
      for (const runner of REQUIRED_CI_RUNNERS) {
        if (!new RegExp(`runner:\\s*${runner.replace(".", "\\.")}\\b`).test(ciText)) {
          findings.push(`.github/workflows/check.yml: required CI runner '${runner}' is missing`);
        }
      }
      const ciRustMatch = ciText.match(/toolchain:\s*([^\s#]+)/);
      if (channelMatch && ciRustMatch && channelMatch[1] !== ciRustMatch[1].replace(/^"|"$/g, "")) {
        findings.push(`.github/workflows/check.yml: Rust toolchain (${ciRustMatch[1]}) must match rust-toolchain.toml (${channelMatch[1]})`);
      }
      for (const m of ciText.matchAll(/node-version:\s*"?(\d+)/g)) {
        if (m[1] !== nvmMajor) {
          findings.push(`.github/workflows/check.yml: node-version (${m[1]}) must match .nvmrc (${nvmMajor})`);
        }
      }
    }

    if (!fs.existsSync(linuxPkgPath)) {
      findings.push(`.github/workflows/linux-packages.yml: missing Linux package build & smoke workflow`);
    } else {
      const linuxText = fs.readFileSync(linuxPkgPath, "utf8");
      const jobs = splitYamlJobs(linuxText);
      const buildJob = jobs.get("build") ?? "";
      const smokeJob = jobs.get("smoke") ?? "";

      const linuxRustMatches = [...linuxText.matchAll(/toolchain:\s*([^\s#]+)/g)];
      if (channelMatch && (linuxRustMatches.length === 0 || linuxRustMatches.some((m) => m[1].replace(/^"|"$/g, "") !== channelMatch[1]))) {
        const actual = linuxRustMatches[0]?.[1] ?? "missing";
        findings.push(`.github/workflows/linux-packages.yml: Rust toolchain (${actual}) must match rust-toolchain.toml (${channelMatch[1]})`);
      }
      const linuxNodeMatches = [...linuxText.matchAll(/node-version:\s*"?(\d+)/g)];
      if (linuxNodeMatches.length === 0 || linuxNodeMatches.some((m) => m[1] !== nvmMajor)) {
        const actual = linuxNodeMatches[0]?.[1] ?? "missing";
        findings.push(`.github/workflows/linux-packages.yml: node-version (${actual}) must match .nvmrc (${nvmMajor})`);
      }
      if (
        !/runner:\s*ubuntu-22\.04(?:\s|$)/m.test(buildJob)
        || !/runner:\s*ubuntu-22\.04-arm(?:\s|$)/m.test(buildJob)
        || /runner:\s*ubuntu-(?:24\.04|latest)\b/.test(buildJob)
      ) {
        findings.push(`.github/workflows/linux-packages.yml: build job must target ubuntu-22.04 and ubuntu-22.04-arm floor runners`);
      }
      if (!/scripts\/linux\/check-glibc\.sh\s+\S+\s+2\.35\b/.test(buildJob)) {
        findings.push(`.github/workflows/linux-packages.yml: build job must enforce GLIBC 2.35 floor via scripts/linux/check-glibc.sh`);
      }
      if (!/runner:\s*ubuntu-22\.04(?:\s|$)/m.test(smokeJob) || !/runner:\s*ubuntu-24\.04(?:\s|$)/m.test(smokeJob)) {
        findings.push(`.github/workflows/linux-packages.yml: smoke job must test packages on both ubuntu-22.04 and ubuntu-24.04`);
      }
      if (!/scripts\/linux\/smoke-test\.sh\s+deb\b/.test(smokeJob) || !/scripts\/linux\/smoke-test\.sh\s+appimage\b/.test(smokeJob)) {
        findings.push(`.github/workflows/linux-packages.yml: smoke job must exercise both deb and appimage via scripts/linux/smoke-test.sh`);
      }
    }
  }

  // 9. Release supply chain and test gates: immutable Actions, Swift tests, full pre-release checks.
  const workflowDir = path.join(rootDir, ".github", "workflows");
  for (const name of ["check.yml", "release.yml", "linux-packages.yml"]) {
    const file = path.join(workflowDir, name);
    if (!fs.existsSync(file)) continue;
    const text = fs.readFileSync(file, "utf8");
    for (const match of text.matchAll(/uses:\s*([^\s#]+)/g)) {
      const target = match[1];
      if (!target.startsWith("./") && !/@[0-9a-f]{40}$/.test(target)) {
        findings.push(`.github/workflows/${name}: Action '${target}' must be pinned to a full commit SHA`);
      }
    }
  }
  const releaseWorkflowPath = path.join(workflowDir, "release.yml");
  if (fs.existsSync(releaseWorkflowPath)) {
    const releaseText = fs.readFileSync(releaseWorkflowPath, "utf8");
    const checkJob = splitYamlJobs(releaseText).get("check") ?? "";
    if (!/^    uses:\s*\.\/\.github\/workflows\/check\.yml\s*$/m.test(checkJob)) {
      findings.push(".github/workflows/release.yml: release must run the complete Check workflow before packaging");
    }
    // A called workflow cannot increase the caller's token permissions.
    const security = fs.existsSync(ciPath) ? splitYamlJobs(fs.readFileSync(ciPath, "utf8")).get("security") : "";
    for (const [, scope] of (security ?? "").matchAll(/^      ([\w-]+): write\s*$/gm)) {
      if (!new RegExp(`^      ${scope}: write\\s*$`, "m").test(checkJob)) {
        findings.push(`.github/workflows/release.yml: Check requires ${scope}: write for the security audit`);
      }
    }
    const gatedBuilds = [...releaseText.matchAll(/needs:\s*\[version,\s*check\]/g)].length;
    if (gatedBuilds < 3) {
      findings.push(".github/workflows/release.yml: macOS, Windows and Linux builds must all depend on the Check job");
    }
  }
  const checkScriptPath = path.join(rootDir, "scripts", "check.mjs");
  if (fs.existsSync(checkScriptPath) && !fs.readFileSync(checkScriptPath, "utf8").includes('run("swift test"')) {
    findings.push("scripts/check.mjs: macOS checks must execute the Swift recorder tests");
  }

  // 10. Core surface CSS tokens, hex palette allowlist, layout, QuickMenu & reduced-motion invariants
  const surfaceCssPath = path.join(rootDir, "src", "styles", "surface.css");
  const mainCssPath = path.join(rootDir, "src", "styles", "main-window.css");
  const libraryCssPath = path.join(rootDir, "src", "styles", "library.css");
  const annotateCssPath = path.join(rootDir, "src", "styles", "annotate.css");
  const quickMenuCssPath = path.join(rootDir, "src", "styles", "quick-menu.css");
  const quickMenuWinPath = path.join(rootDir, "src", "windows", "QuickMenuWindow.tsx");
  const appCssPath = path.join(rootDir, "src", "styles", "app.css");
  const varsCssPath = path.join(rootDir, "src", "styles", "variables.css");

  if (!fs.existsSync(path.join(rootDir, "src", "App.tsx"))) {
    findings.push(`src/App.tsx: missing root application component`);
  }

  if (!fs.existsSync(surfaceCssPath)) {
    findings.push(`src/styles/surface.css: missing app surface token stylesheet`);
  } else {
    const surfaceCss = stripCssComments(fs.readFileSync(surfaceCssPath, "utf8"));
    const darkIdx = surfaceCss.indexOf('[data-theme="dark"]');
    const lightPart = darkIdx >= 0 ? surfaceCss.slice(0, darkIdx) : surfaceCss;
    const darkPart = darkIdx >= 0 ? surfaceCss.slice(darkIdx) : "";
    for (const token of REQUIRED_SURFACE_COLOR_TOKENS) {
      if (!new RegExp(`(?:^|[;{\\s])${token}\\s*:\\s*[^;{}]+`).test(lightPart)) {
        findings.push(`src/styles/surface.css: missing required light-mode surface token '${token}'`);
      }
      if (!new RegExp(`(?:^|[;{\\s])${token}\\s*:\\s*[^;{}]+`).test(darkPart)) {
        findings.push(`src/styles/surface.css: missing required [data-theme="dark"] override for '${token}'`);
      }
    }
    if (!/(?:^|[;{\s])--side-w\s*:\s*clamp\(\s*176px\s*,\s*18\.5vw\s*,\s*200px\s*\)/.test(lightPart)) {
      findings.push(`src/styles/surface.css: missing responsive sidebar token '--side-w: clamp(176px, 18.5vw, 200px)'`);
    }
  }

  if (!fs.existsSync(mainCssPath)) {
    findings.push(`src/styles/main-window.css: missing main-window stylesheet`);
  } else {
    const mainCssRaw = fs.readFileSync(mainCssPath, "utf8");
    const mainCss = stripCssComments(mainCssRaw);
    if (!/\.mw-toolbar\s*\{[^}]*\bheight:\s*52px\b/.test(mainCss)) {
      findings.push(`src/styles/main-window.css: .mw-toolbar must keep fixed 52px height`);
    }
    if (!/\.mw-scroll\s*\{[^}]*\boverscroll-behavior:\s*none\b/.test(mainCss)) {
      findings.push(`src/styles/main-window.css: .mw-scroll must set overscroll-behavior: none`);
    }
    if (!/:focus-visible\b[^{]*\{[^}]*\boutline:\s*(?!\s*(?:none|0(?:px)?)\s*[;}])\S/.test(mainCss)) {
      findings.push(`src/styles/main-window.css: must preserve visible :focus-visible outline rule`);
    }
  }

  for (const cssPath of [mainCssPath, libraryCssPath]) {
    if (!fs.existsSync(cssPath)) continue;
    const raw = fs.readFileSync(cssPath, "utf8");
    const clean = neutralizeCssNonCode(raw);
    for (const decl of clean.matchAll(/(?:--[a-zA-Z0-9_-]+|[a-zA-Z-]+)\s*:\s*([^;{}]+)(?=[;}])/g)) {
      const valueText = decl[1];
      const valueStart = decl.index + decl[0].length - valueText.length;
      for (const hexMatch of valueText.matchAll(/#[0-9a-fA-F]{3,8}\b/g)) {
        const hex = hexMatch[0];
        if (!ALLOWED_SURFACE_HEX_COLORS.has(hex.toLowerCase())) {
          findings.push(
            `${rel(cssPath)}:${lineOf(raw, valueStart + hexMatch.index)} raw hex color '${hex}' is not allowed; reuse surface.css theme tokens (var(--win), var(--group), var(--fill), var(--sep), var(--text1)..var(--text4), var(--accent), var(--red))`,
          );
        }
      }
    }
  }

  if (!fs.existsSync(annotateCssPath)) {
    findings.push(`src/styles/annotate.css: missing annotate stylesheet`);
  } else {
    const annotateCss = stripCssComments(fs.readFileSync(annotateCssPath, "utf8"));
    if (!/\.annotate-toolbar\s*\{[^}]*\bheight:\s*52px\b/.test(annotateCss)) {
      findings.push(`src/styles/annotate.css: .annotate-toolbar must keep fixed 52px height`);
    }
    if (!/:focus-visible\b[^{]*\{[^}]*\boutline:\s*(?!\s*(?:none|0(?:px)?)\s*[;}])\S/.test(annotateCss)) {
      findings.push(`src/styles/annotate.css: must preserve visible :focus-visible outline rule`);
    }
  }

  if (!fs.existsSync(quickMenuCssPath)) {
    findings.push(`src/styles/quick-menu.css: missing quick-menu stylesheet`);
  } else {
    const qmCss = stripCssComments(fs.readFileSync(quickMenuCssPath, "utf8"));
    if (!/\.palette-root\s*\{[^}]*\bpadding:\s*12px\b/.test(qmCss)) {
      findings.push(`src/styles/quick-menu.css: .palette-root must keep 12px outer padding`);
    }
    if (!/\.palette\s*\{[^}]*\bbackground:\s*#ffffff\b/i.test(qmCss)) {
      findings.push(`src/styles/quick-menu.css: .palette must keep #ffffff background`);
    }
    if (!/\.palette-item\s*\{[^}]*\bmin-height:\s*32px\b/.test(qmCss)) {
      findings.push(`src/styles/quick-menu.css: .palette-item must keep 32px min-height`);
    }
  }
  if (!fs.existsSync(quickMenuWinPath)) {
    findings.push(`src/windows/QuickMenuWindow.tsx: missing QuickMenuWindow component`);
  } else {
    const qmTsx = fs.readFileSync(quickMenuWinPath, "utf8");
    const widthMatch = qmTsx.match(/\bPANEL_WIDTH\b[^=]*=\s*\{([^}]+)\}/);
    const widthBody = widthMatch ? widthMatch[1] : "";
    if (!/\bmenu\s*:\s*176\b/.test(widthBody) || !/\bwindows\s*:\s*280\b/.test(widthBody) || !/\bpolish\s*:\s*420\b/.test(widthBody)) {
      findings.push(`src/windows/QuickMenuWindow.tsx: PANEL_WIDTH must preserve { menu: 176, windows: 280, polish: 420 }`);
    }
  }

  if (fs.existsSync(appCssPath)) {
    const appCss = fs.readFileSync(appCssPath, "utf8");
    if (!/:root\[data-vt="page"\]::view-transition-old\(root\)\s*\{\s*display:\s*none;\s*\}/.test(appCss)) {
      findings.push(`src/styles/app.css: page view transitions must hide ::view-transition-old(root) to prevent macOS sidebar flash`);
    }
  }
  if (!fs.existsSync(varsCssPath)) {
    findings.push(`src/styles/variables.css: missing design token stylesheet`);
  } else {
    const varsCss = stripCssComments(fs.readFileSync(varsCssPath, "utf8"));
    if (!/\[data-motion="reduced"\]/.test(varsCss)) {
      findings.push(`src/styles/variables.css: reduced-motion token overrides ([data-motion="reduced"]) must be preserved`);
    }
    const rootMatch = varsCss.match(/:root\s*\{([\s\S]*?)\}/);
    const rootBlock = rootMatch ? rootMatch[1] : "";
    for (const [token, valuePattern] of REQUIRED_VARIABLES_ROOT_TOKENS) {
      const m = rootBlock.match(new RegExp(`(?:^|[;{\\s])${token}\\s*:\\s*([^;{}]+)`));
      if (!m || !valuePattern.test(m[1].trim())) {
        findings.push(`src/styles/variables.css: :root must preserve token '${token}'`);
      }
    }
  }

  // 11. Atomic JSON persistence & in-memory rollback on write failure.
  // Every non-test serde_json::to_writer* call must write inside a storage::replace_file closure,
  // raw fs::write(..., serde_json::to_...) is forbidden, and writing `&self.<field>` after mutating memory
  // must sit in `if let Err`/`match` that restores that field.
  for (const file of rustFiles) {
    const r = rel(file);
    if (/(?:^|\/)(?:tests|.*_tests?)\.rs$/.test(r)) continue;
    const text = fs.readFileSync(file, "utf8").split("#[cfg(test)]")[0];

    const replaceFileSpans = findCallSpans(text, /\b(?:storage::)?replace_file\s*\(/g);
    for (const match of text.matchAll(/serde_json::to_writer(?:_pretty)?\s*\(\s*([^,)]+)/g)) {
      const writerArg = match[1].trim();
      const insideReplaceFile = replaceFileSpans.some(([start, end]) => match.index > start && match.index < end);
      const createsRawFile = /\b(?:File::create|File::open|OpenOptions)\b/.test(writerArg);
      if (!insideReplaceFile || createsRawFile) {
        findings.push(
          `${r}:${lineOf(text, match.index)} persisted JSON serialization must route through atomic storage::replace_file / write_json_atomic`,
        );
      }
    }
    for (const match of text.matchAll(/(?:\bstd::)?\bfs::write\s*\([\s\S]{0,240}?serde_json::to_(?:string|string_pretty|vec|vec_pretty)\b/g)) {
      findings.push(
        `${r}:${lineOf(text, match.index)} do not persist JSON with non-atomic fs::write; use storage::write_json_atomic or storage::replace_file`,
      );
    }
    for (const match of text.matchAll(/\blet\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*(?::[^=]+)?=\s*serde_json::to_(?:string|string_pretty|vec|vec_pretty)\b[\s\S]{0,240}?(?:\bstd::)?\bfs::write\s*\([^,]+,\s*&?\1\b/g)) {
      findings.push(
        `${r}:${lineOf(text, match.index)} do not persist JSON with non-atomic fs::write; use storage::write_json_atomic or storage::replace_file`,
      );
    }

    for (const match of text.matchAll(/write_json_atomic\(\s*&self\.\w+\s*,\s*&self\.(\w+)\s*\)/g)) {
      const field = match[1];
      const before = text.slice(Math.max(0, match.index - 40), match.index);
      const after = text.slice(match.index + match[0].length, match.index + match[0].length + 400);
      const guarded = /(?:if\s+let\s+Err\([^)]*\)\s*=|match)\s*$/.test(before);
      const restores = new RegExp(`self\\.${field}(?:\\s*=[^=]|\\.(?:insert|remove|push|truncate|clear|retain|extend)\\()`).test(after);
      if (!guarded || !restores) {
        findings.push(
          `${r}:${lineOf(text, match.index)} write_json_atomic(&self.${field}) after mutating memory must restore self.${field} on Err (or write a local and commit after success)`,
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
