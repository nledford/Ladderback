import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { brotliDecompressSync, gunzipSync } from "node:zlib";
import { precompress } from "./precompress.ts";
import { identifyUiArtifact } from "./ui-artifact.ts";

const HTML = `<html><head><title>UI</title></head><body>${"page ".repeat(300)}</body></html>`;

function inScratch(run: (folder: string) => void): void {
  const folder = mkdtempSync(join(tmpdir(), "ui-artifact-"));
  try {
    mkdirSync(join(folder, "assets"));
    writeFileSync(join(folder, "index.html"), HTML);
    writeFileSync(join(folder, "assets", "app.js"), "script ".repeat(300));
    run(folder);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

test("the marker is in the head and unchanged output keeps its identity", () => {
  inScratch((folder) => {
    const first = identifyUiArtifact(folder);
    const html = readFileSync(join(folder, "index.html"), "utf8");
    assert.match(first, /^[0-9a-f]{64}$/);
    assert.equal(html, HTML.replace("</head>", `<meta name="ladderback-ui-artifact" content="${first}"></head>`));
    assert.equal(identifyUiArtifact(folder), first);
    assert.equal(readFileSync(join(folder, "index.html"), "utf8"), html);
  });
});

test("changes to asset bytes, paths and HTML change the identity", () => {
  inScratch((folder) => {
    const original = identifyUiArtifact(folder);
    writeFileSync(join(folder, "assets", "app.js"), "changed");
    const changed = identifyUiArtifact(folder);
    assert.notEqual(changed, original);
    rmSync(join(folder, "assets", "app.js"));
    writeFileSync(join(folder, "assets", "other.js"), "changed");
    const renamed = identifyUiArtifact(folder);
    assert.notEqual(renamed, changed);
    writeFileSync(join(folder, "index.html"), HTML.replace("UI", "new UI"));
    assert.notEqual(identifyUiArtifact(folder), renamed);
  });
});

test("compressed copies do not affect the identity and include the marker", () => {
  inScratch((folder) => {
    const identity = identifyUiArtifact(folder);
    precompress(folder);
    const index = join(folder, "index.html");
    const html = readFileSync(index);
    assert.deepEqual(brotliDecompressSync(readFileSync(`${index}.br`)), html);
    assert.deepEqual(gunzipSync(readFileSync(`${index}.gz`)), html);
    writeFileSync(join(folder, "assets", "app.js.br"), "different compressed bytes");
    writeFileSync(join(folder, "assets", "extra.gz"), "another compressed copy");
    assert.equal(identifyUiArtifact(folder), identity);
  });
});

test("file creation order does not affect the identity", () => {
  inScratch((first) =>
    inScratch((second) => {
      writeFileSync(join(first, "assets", "a"), "a");
      writeFileSync(join(first, "assets", "z"), "z");
      writeFileSync(join(second, "assets", "z"), "z");
      writeFileSync(join(second, "assets", "a"), "a");
      assert.equal(identifyUiArtifact(first), identifyUiArtifact(second));
    }),
  );
});
