import { spawnSync } from "node:child_process";

const result = spawnSync("git", ["symbolic-ref", "--quiet", "--short", "HEAD"], { encoding: "utf8" });
if (result.status !== 0 || !result.stdout?.trim().startsWith("codex/")) {
  console.error("Task delivery requires a codex/ branch. Check the current branch with git status --short --branch.");
  process.exitCode = 1;
}
