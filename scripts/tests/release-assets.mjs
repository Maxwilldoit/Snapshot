import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { releasePlan } from "../release-assets.mjs";

for (const scope of ["all", "windows"]) {
  test(`release ${scope} keeps the two editions and their updater feeds separate`, () => {
    const [standard, lite] = releasePlan("1.2.3", scope);
    const config = (edition) => JSON.parse(readFileSync(`src-tauri/tauri${edition}.conf.json`, "utf8"));
    const base = config("");
    const small = config(".lite");
    assert.notEqual(base.identifier, small.identifier);
    assert.equal(small.mainBinaryName, small.productName);
    assert.deepEqual(small.build.features, ["lite"]);
    assert.notEqual(standard.manifest, lite.manifest);
    for (const [plan, app] of [[standard, base], [lite, small]]) {
      assert.ok(app.plugins.updater.endpoints[0].endsWith("/" + plan.manifest));
      assert.equal(plan.files.size, scope === "all" ? 8 : 2);
      for (const file of plan.files.keys()) assert.ok(file.startsWith(app.productName + "-1.2.3-"));
      const targets = [...plan.files.values()].flat();
      assert.equal(new Set(targets).size, scope === "all" ? 14 : 4);
      assert.equal(targets.length, new Set(targets).size);
      if (scope === "windows") assert.ok(targets.every((t) => t.startsWith("windows-")));
    }
    assert.deepEqual([...standard.files.values()], [...lite.files.values()]);
  });
}
