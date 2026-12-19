// Writes THIRD-PARTY-NOTICES.txt: the licenses of everything Nightprowl ships, which
// MIT, Apache-2.0 and the other permissive licenses require us to pass on.
//
// Rust: every crate the app links (normal dependencies, all platforms; dev and build
// dependencies are left out), from `cargo metadata`. npm: the production dependencies
// bundled into the frontend, from `npm ls --omit=dev`. License files are read from each
// package's own folder; identical texts are printed once with the packages that use them.
//
//   npm run notices             regenerate the file
//   npm run notices -- --check  exit 1 if the file is out of date (CI)
//
// No dependencies of its own; needs cargo and npm on PATH and `npm ci` already run.

import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const outFile = join(root, "THIRD-PARTY-NOTICES.txt");
const check = process.argv.includes("--check");

const LICENSE_FILE = /^(licen[cs]e|copying|copyright|notice|unlicense)([-._ ].*)?$/i;

function run(cmd, args) {
  const options = { cwd: root, encoding: "utf8", maxBuffer: 256 * 1024 * 1024, stdio: ["ignore", "pipe", "inherit"] };
  if (cmd === "npm") {
    // Under `npm run`, call npm's own script with this Node. Otherwise npm is npm.cmd on
    // Windows, which only runs through a shell; the command line is fixed text.
    if (process.env.npm_execpath) return execFileSync(process.execPath, [process.env.npm_execpath, ...args], options);
    if (process.platform === "win32") return execFileSync(["npm", ...args].join(" "), { ...options, shell: true });
  }
  return execFileSync(cmd, args, options);
}

const normalize = (text) => text.replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").trim();

function licenseTexts(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((f) => LICENSE_FILE.test(f) && statSync(join(dir, f)).isFile())
    .sort()
    .map((f) => ({ file: f, text: normalize(readFileSync(join(dir, f), "utf8")) }))
    .filter((t) => t.text.length > 0);
}

function rustPackages() {
  const meta = JSON.parse(
    run("cargo", ["metadata", "--format-version", "1", "--locked", "--manifest-path", "src-tauri/Cargo.toml"]),
  );
  const byId = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set();
  const queue = [meta.resolve.root];
  while (queue.length) {
    const node = nodes.get(queue.pop());
    for (const dep of node.deps) {
      const shipped = dep.dep_kinds.some((k) => k.kind === null);
      if (shipped && !seen.has(dep.pkg)) {
        seen.add(dep.pkg);
        queue.push(dep.pkg);
      }
    }
  }
  return [...seen].map((id) => {
    const p = byId.get(id);
    return {
      name: p.name,
      version: p.version,
      license: p.license ?? (p.license_file ? `see ${p.license_file}` : "unknown"),
      source: p.repository ?? `https://crates.io/crates/${p.name}`,
      texts: licenseTexts(dirname(p.manifest_path)),
    };
  });
}

function npmPackages() {
  const dirs = run("npm", ["ls", "--omit=dev", "--all", "--parseable"])
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean)
    .filter((d) => resolve(d) !== root);
  const seen = new Map();
  for (const dir of dirs) {
    const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
    const key = `${pkg.name}@${pkg.version}`;
    if (seen.has(key)) continue;
    const license =
      typeof pkg.license === "string" ? pkg.license : (pkg.license?.type ?? pkg.licenses?.map((l) => l.type).join(" OR "));
    const repo = typeof pkg.repository === "string" ? pkg.repository : pkg.repository?.url;
    seen.set(key, {
      name: pkg.name,
      version: pkg.version,
      license: license ?? "unknown",
      source: (repo ?? `https://www.npmjs.com/package/${pkg.name}`).replace(/^git\+/, ""),
      texts: licenseTexts(dir),
    });
  }
  return [...seen.values()];
}

const byName = (a, b) => a.name.localeCompare(b.name, "en") || a.version.localeCompare(b.version, "en");

function section(title, packages) {
  packages.sort(byName);
  const out = [];
  out.push("=".repeat(78), title, "=".repeat(78), "");
  out.push(`${packages.length} packages:`, "");
  for (const p of packages) out.push(`  ${p.name} ${p.version}  (${p.license})  ${p.source}`);
  out.push("");

  // One copy of each distinct license text, followed by the packages it came from.
  const texts = new Map();
  for (const p of packages) {
    for (const t of p.texts) {
      if (!texts.has(t.text)) texts.set(t.text, []);
      texts.get(t.text).push(`${p.name} ${p.version} (${t.file})`);
    }
  }
  const ordered = [...texts.entries()].sort((a, b) => a[1][0].localeCompare(b[1][0], "en"));
  for (const [text, users] of ordered) {
    out.push("-".repeat(78), "Used by:", ...users.map((u) => `  ${u}`), "-".repeat(78), "", text, "");
  }

  const without = packages.filter((p) => p.texts.length === 0);
  if (without.length) {
    out.push("-".repeat(78));
    out.push("These packages ship no license file of their own; their license is the one");
    out.push("named above, and its full text is at the source address:");
    for (const p of without) out.push(`  ${p.name} ${p.version}  (${p.license})  ${p.source}`);
    out.push("");
  }
  return { lines: out, without: without.length };
}

const rust = section("Rust crates (the Nightprowl program)", rustPackages());
const npm = section("npm packages (the Nightprowl window)", npmPackages());

const header = [
  "Third-party notices for Nightprowl",
  "",
  "Nightprowl itself is licensed under MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE).",
  "It includes the third-party software listed below, each under its own license.",
  "",
  "Windows builds also include VcXsrv (https://github.com/marchaesen/vcxsrv), an X server",
  "run as a separate program for SSH X11 forwarding. It is licensed under GPL-3.0 and",
  "contains components under their own licenses; its license is in vcxsrv/COPYING and",
  "the address of its exact source is in vcxsrv/SOURCE.txt, next to this file.",
  "",
  "This file is generated by scripts/generate-notices.mjs; do not edit it by hand.",
  "",
];

const content = [...header, ...rust.lines, ...npm.lines].join("\n").trimEnd() + "\n";

if (check) {
  const current = existsSync(outFile) ? readFileSync(outFile, "utf8").replace(/\r\n/g, "\n") : "";
  if (current !== content) {
    console.error("THIRD-PARTY-NOTICES.txt is out of date: run `npm run notices` and commit it.");
    process.exit(1);
  }
  console.log("THIRD-PARTY-NOTICES.txt is up to date.");
} else {
  writeFileSync(outFile, content);
  console.log(
    `Wrote THIRD-PARTY-NOTICES.txt (${Math.round(content.length / 1024)} KiB). ` +
      `Without a license file: ${rust.without} crates, ${npm.without} npm packages.`,
  );
}
