// Writes dist/THIRD_PARTY_LICENSES.txt: the license texts of the npm packages that the build ships.
// MIT, ISC and BSD ask that the notice travels with every copy, and the demo is a copy.
// Runs after `vite build` (see the build script in package.json).
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const DIST = new URL("../dist/", import.meta.url);
const LICENSE_FILE = /^(licen[cs]e|copying|notice)(\.|$)/i;

/**
 * Decides what goes into the file for one package.
 * pkg: { name, version, license (SPDX id), path (folder in node_modules) }
 * files: the names in pkg.path that look like license files (may be empty)
 * Return the text to write, null to leave the package out, or throw to stop the build.
 */
function licenseText(pkg, files) {
  // Type definitions only; nothing of them ends up in the build.
  if (pkg.name.startsWith("@types/")) return null;
  if (files.length > 0) return readFileSync(join(pkg.path, files[0]), "utf8");
  const same = SAME_LICENSE_AS[pkg.name];
  if (same) {
    const other = packages.find((p) => p.name === same);
    if (other) return licenseText(other, licenseFiles(other));
  }
  // Stop rather than ship a package without its notice. Add it to SAME_LICENSE_AS once checked.
  throw new Error(`${pkg.name}@${pkg.version} (${pkg.license}) has no license file`);
}

/** Packages without a license file, and the package whose license text they share (checked by hand). */
const SAME_LICENSE_AS = {
  // Lives in github.com/facebook/react (compiler/packages/react-compiler-runtime); same LICENSE as react.
  "react-compiler-runtime": "react",
};

function licenseFiles(pkg) {
  return existsSync(pkg.path) ? readdirSync(pkg.path).filter((f) => LICENSE_FILE.test(f)) : [];
}

const listed = JSON.parse(
  execFileSync("pnpm", ["licenses", "list", "--prod", "--json"], { encoding: "utf8" }),
);
const packages = Object.values(listed)
  .flat()
  .flatMap((p) =>
    p.versions.map((version, i) => ({
      name: p.name,
      version,
      license: p.license,
      path: p.paths[i],
    })),
  )
  .sort((a, b) => a.name.localeCompare(b.name));

const sections = [];
for (const pkg of packages) {
  const text = licenseText(pkg, licenseFiles(pkg));
  if (text == null) continue;
  sections.push(`${pkg.name}@${pkg.version} (${pkg.license})\n\n${text.trim()}\n`);
}

const notices = readFileSync(new URL("../../../THIRD_PARTY_NOTICES.md", import.meta.url), "utf8");
const out = [
  "Third-party licenses for this build",
  "",
  notices.trim(),
  "",
  "# npm packages",
  "",
  sections.join(`\n${"-".repeat(72)}\n\n`),
].join("\n");
writeFileSync(join(DIST.pathname, "THIRD_PARTY_LICENSES.txt"), out);
console.log(`THIRD_PARTY_LICENSES.txt: ${sections.length} packages`);
