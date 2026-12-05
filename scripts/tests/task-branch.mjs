import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const gate = fileURLToPath(new URL("../check-task-branch.mjs", import.meta.url));

test("task delivery accepts codex branches and rejects main and detached HEAD", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "snapshot-task-branch-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const git = (...args) => {
    const result = spawnSync("git", args, { cwd, encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
  };
  const check = () => spawnSync(process.execPath, [gate], { cwd }).status;

  git("init", "-b", "main");
  git("-c", "user.name=Test", "-c", "user.email=test@localhost", "-c", "commit.gpgSign=false", "commit", "--allow-empty", "-m", "fixture");
  assert.equal(check(), 1);
  git("switch", "-c", "codex/task");
  assert.equal(check(), 0);
  git("switch", "--detach");
  assert.equal(check(), 1);
});
