import { execFileSync } from "node:child_process";
import { readFileSync, statSync, unlinkSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

// Each edition has its own signed update feed. Reuse one signature for all
// updater targets that install the same file (e.g. both universal Mac slices).
export function releasePlan(version, platforms) {
  return ["snapshot", "snapshot-lite"].map((product) => {
    const prefix = `${product}-${version}-`;
    const files = new Map();
    for (const [target, arch] of [["x86_64", "x64"], ["aarch64", "arm64"]]) {
      files.set(`${prefix}windows-${arch}.exe`, [`windows-${target}`, `windows-${target}-nsis`]);
    }
    if (platforms === "all") {
      files.set(`${prefix}macos-universal.zip`, []);
      files.set(`${prefix}macos-universal.app.tar.gz`, [
        "darwin-aarch64", "darwin-aarch64-app", "darwin-x86_64", "darwin-x86_64-app",
      ]);
      for (const arch of ["x86_64", "aarch64"]) {
        files.set(`${prefix}linux-${arch}.deb`, [`linux-${arch}-deb`]);
        files.set(`${prefix}linux-${arch}.AppImage`, [`linux-${arch}`, `linux-${arch}-appimage`]);
      }
    }
    return { manifest: product === "snapshot" ? "latest.json" : "latest-lite.json", files };
  });
}

function sign(path, version) {
  execFileSync("npx", ["tauri", "signer", "sign", "-p", "", "--app-version", version, path]);
  const signature = readFileSync(`${path}.sig`, "utf8").trim();
  unlinkSync(`${path}.sig`);
  if (!signature) throw new Error(`Empty signature for ${path}`);
  return signature;
}

function main() {
  const { VERSION: version, PLATFORMS, GITHUB_REPOSITORY, TAG, TAURI_SIGNING_PRIVATE_KEY } = process.env;
  if (!TAURI_SIGNING_PRIVATE_KEY) throw new Error("TAURI_SIGNING_PRIVATE_KEY secret is missing");
  const plan = releasePlan(version, PLATFORMS);
  const names = plan.flatMap(({ files }) => [...files.keys()]);
  const dir = "dist/release";
  for (const name of names) {
    const stat = statSync(`${dir}/${name}`);
    if (!stat.isFile() || !stat.size) throw new Error(`Invalid release asset ${name}`);
  }
  const base = `https://github.com/${GITHUB_REPOSITORY}/releases/download/${TAG}`;
  const notes = readFileSync("dist/release-notes.md", "utf8");
  const pub_date = new Date().toISOString();
  for (const { manifest, files } of plan) {
    const platforms = {};
    for (const [name, targets] of files) {
      if (!targets.length) continue;
      const signature = sign(`${dir}/${name}`, version);
      for (const target of targets) platforms[target] = { url: `${base}/${name}`, signature };
    }
    writeFileSync(`${dir}/${manifest}`, JSON.stringify({ version, notes, pub_date, platforms }, null, 2));
    names.push(manifest);
  }
  writeFileSync("dist/assets.txt", names.join("\n") + "\n");
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
