// Identify the uncompressed Trunk output before precompression. The marker is
// excluded from its own digest so rerunning the hook leaves the identity stable.
import { createHash, type Hash } from "node:crypto";
import { readdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const MARKER = /<meta name="ladderback-ui-artifact" content="[0-9a-f]{64}">/g;

function frame(hash: Hash, bytes: Buffer): void {
  const length = Buffer.alloc(8);
  length.writeBigUInt64BE(BigInt(bytes.length));
  hash.update(length).update(bytes);
}

/** Write an identity for the HTML and every uncompressed asset in the staging folder. */
export function identifyUiArtifact(folder: string): string {
  const index = path.join(folder, "index.html");
  const html = readFileSync(index, "utf8").replace(MARKER, "");
  if (!html.includes("</head>")) throw new Error("UI index.html has no closing head tag");

  const files = readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && !entry.name.endsWith(".br") && !entry.name.endsWith(".gz"))
    .map((entry) => path.relative(folder, path.join(entry.parentPath, entry.name)).split(path.sep).join("/"))
    .filter((name) => name !== "index.html")
    .sort((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)));

  const hash = createHash("sha256");
  frame(hash, Buffer.from(html));
  for (const name of files) {
    frame(hash, Buffer.from(name));
    frame(hash, readFileSync(path.join(folder, name)));
  }
  const identity = hash.digest("hex");
  writeFileSync(index, html.replace("</head>", `<meta name="ladderback-ui-artifact" content="${identity}"></head>`));
  return identity;
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  const folder = process.argv[2];
  if (!folder) {
    console.error("usage: node scripts/ui-artifact.ts <folder>");
    process.exit(2);
  }
  identifyUiArtifact(folder);
}
