// Print the license texts of every crate built into the Windows executable.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";

const args = [
  "metadata",
  "--format-version=1",
  "--locked",
  "--filter-platform=x86_64-pc-windows-msvc",
];
const meta = JSON.parse(execFileSync("cargo", args, { maxBuffer: 2 ** 28 }));
const wanted = /^(licen[sc]e|copying|copyright|notice|unlicense|ofl|ufl)/i;
const source = /\.(rs|toml|json|py|sh)$/i;

function texts(dir) {
  return readdirSync(dir)
    .filter((name) => wanted.test(name) && !source.test(name))
    .flatMap((name) => {
      const path = join(dir, name);
      return statSync(path).isDirectory()
        ? readdirSync(path).map((file) => join(path, file))
        : [path];
    })
    .filter((path) => statSync(path).isFile())
    .map((path) => readFileSync(path, "utf8").trim());
}

const groups = new Map();
for (const p of meta.packages.filter((p) => p.source)) {
  const root = dirname(p.manifest_path);
  const fonts = join(root, "fonts");
  const found = [...texts(root), ...(existsSync(fonts) ? texts(fonts) : [])];
  if (!found.length) {
    console.error(`No license file: ${p.name} ${p.version} (${p.license})`);
    found.push(`Licensed under ${p.license}. The package ships no license file.`);
  }
  const label = `${p.name} ${p.version} (${p.license}) ${p.repository ?? ""}`.trim();
  for (const text of new Set(found)) groups.set(text, [...(groups.get(text) ?? []), label]);
}
if (!groups.size) throw Error("No third-party packages found");
const rule = "=".repeat(80);
for (const [text, names] of groups) console.log(`${rule}\n${names.join("\n")}\n\n${text}\n`);
