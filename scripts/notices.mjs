// Writes THIRD-PARTY-NOTICES.txt: every library that ends up in the Windows app, the macOS app
// and the web server, with its license text.
//   node scripts/notices.mjs           writes the file
//   node scripts/notices.mjs --check   writes nothing; fails when the list in the file is out of date
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.dirname(HERE);
// Texts that no package ships, taken from the original repositories.
const STORED = path.join(HERE, "notices");
const OUTPUT = path.join(ROOT, "THIRD-PARTY-NOTICES.txt");

// Cargo package folder, target triple, name in the notices.
const TARGETS = [
  ["src-tauri", "x86_64-pc-windows-msvc", "Windows"],
  ["src-tauri", "aarch64-apple-darwin", "macOS"],
  ["server", "x86_64-unknown-linux-gnu", "웹 서버"],
];
const SCREEN = "화면";
const PLACES = [...TARGETS.map(([, , place]) => place), SCREEN];

// webview2-com-sys ships WebView2Loader.dll without saying which SDK it is from, so the version
// here was read from the x64/WebView2Loader.dll of this crate version.
const WEBVIEW2_CRATE_VERSION = "0.39.1";
const WEBVIEW2_LOADER_VERSION = "1.0.3800.47";

// What is included without being a package: name, license, place, stored text files.
const EXTRAS = [
  {
    name: `WebView2Loader (Microsoft WebView2 SDK) ${WEBVIEW2_LOADER_VERSION}`,
    license: "BSD-3-Clause",
    place: "Windows",
    files: ["webview2-sdk-license.txt", "webview2-sdk-notice.txt"],
  },
  { name: "NSIS (설치 프로그램)", license: "zlib/libpng 등", place: "Windows 설치 파일", files: ["nsis.txt"] },
  {
    name: "Rust 표준 라이브러리",
    license: "MIT OR Apache-2.0",
    place: "Windows, macOS, 웹 서버",
    files: ["rust-mit.txt"],
  },
];
// Third-party crates that the standard library itself brings into the programs.
const STD_CRATES = [
  "addr2line",
  "adler2",
  "cfg-if",
  "gimli",
  "hashbrown",
  "libc",
  "memchr",
  "miniz_oxide",
  "object",
  "rustc-demangle",
  "rustc-literal-escaper",
  "windows-link",
];

const LICENSE_FILE = /^(licen[sc]e|copying|copyright|notice|unlicense)/i;
const RULE = "=".repeat(78);
const THIN_RULE = "-".repeat(78);
const LIST_TITLE = "1. 목록 (이름 버전 | 라이선스 | 들어가는 곳)";

function fail(message) {
  console.error(`notices: ${message}`);
  process.exit(1);
}

// The same text on every PC: no BOM, no CR, no trailing spaces.
function readText(file) {
  return fs
    .readFileSync(file, "utf8")
    .replace(/^\uFEFF/, "")
    .replace(/\r\n/g, "\n")
    .replace(/[ \t]+$/gm, "")
    .trim();
}

const readStored = (name) => readText(path.join(STORED, name));

function cargoMetadata(folder, target) {
  const manifest = path.join(ROOT, folder, "Cargo.toml");
  const args = ["metadata", "--format-version", "1", "--locked", "--filter-platform", target];
  const output = execFileSync("cargo", [...args, "--manifest-path", manifest], {
    maxBuffer: 1 << 28,
    stdio: ["ignore", "pipe", "pipe"],
  });
  return JSON.parse(output);
}

function addPackage(packages, key, info, place) {
  if (!packages.has(key)) packages.set(key, { ...info, places: new Set() });
  packages.get(key).places.add(place);
}

// Follows normal dependencies only: build and dev dependencies are not in the program.
function addCrates(packages, folder, target, place) {
  const data = cargoMetadata(folder, target);
  const nodes = new Map(data.resolve.nodes.map((n) => [n.id, n]));
  const byId = new Map(data.packages.map((p) => [p.id, p]));
  const seen = new Set();
  const stack = [data.resolve.root];
  while (stack.length) {
    const id = stack.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    const p = byId.get(id);
    // A proc macro runs in the compiler: neither it nor what only it uses is in the program.
    const procMacro = p.targets.some((t) => t.kind.includes("proc-macro"));
    if (id !== data.resolve.root && procMacro) continue;
    // No source means one of our own crates.
    if (p.source) {
      const info = {
        name: p.name,
        version: p.version,
        license: p.license,
        licenseFile: p.license_file,
        repo: p.repository || `https://crates.io/crates/${p.name}`,
        dir: path.dirname(p.manifest_path),
      };
      addPackage(packages, `${p.name} ${p.version}`, info, place);
    }
    for (const dep of nodes.get(id).deps) {
      if (dep.dep_kinds.some((k) => k.kind === null)) stack.push(dep.pkg);
    }
  }
}

// Development and optional packages are not bundled into the screen code.
function addNpmPackages(packages) {
  const lock = JSON.parse(fs.readFileSync(path.join(ROOT, "package-lock.json"), "utf8")).packages;
  for (const [key, entry] of Object.entries(lock)) {
    if (!key || entry.dev || entry.optional) continue;
    const dir = path.join(ROOT, key);
    const json = JSON.parse(fs.readFileSync(path.join(dir, "package.json"), "utf8"));
    const url = typeof json.repository === "string" ? json.repository : json.repository?.url;
    const repo = (url || `https://www.npmjs.com/package/${json.name}`)
      .replace(/^git\+/, "")
      .replace(/\.git$/, "");
    const info = { name: json.name, version: json.version, license: json.license, repo, dir };
    addPackage(packages, `npm:${json.name} ${json.version}`, info, SCREEN);
  }
}

function collectPackages() {
  const packages = new Map();
  for (const [folder, target, place] of TARGETS) addCrates(packages, folder, target, place);
  addNpmPackages(packages);
  return packages;
}

// True when the license expression can be met without GPL, LGPL or AGPL:
// one side of an OR is enough, every side of an AND is needed.
function usableWithoutGpl(expression) {
  // Old crates write "MIT/Apache-2.0" for OR.
  const tokens = expression.replace(/\//g, " OR ").match(/\(|\)|[^\s()]+/g) ?? [];
  let at = 0;
  const either = () => {
    let ok = all();
    while (tokens[at] === "OR") {
      at++;
      ok = all() || ok;
    }
    return ok;
  };
  const all = () => {
    let ok = one();
    while (tokens[at] === "AND") {
      at++;
      ok = one() && ok;
    }
    return ok;
  };
  const one = () => {
    const token = tokens[at++];
    if (token === "(") {
      const ok = either();
      at++;
      return ok;
    }
    // An exception only adds permissions.
    if (tokens[at] === "WITH") at += 2;
    return !/^[AL]?GPL/i.test(token);
  };
  return either();
}

function checkPackages(packages) {
  for (const p of packages.values()) {
    const who = `${p.name} ${p.version}`;
    if (!p.license) fail(`${who} has no license field. Find out its license before shipping it.`);
    if (!usableWithoutGpl(p.license)) fail(`${who} is offered only under GPL/LGPL/AGPL: ${p.license}`);
  }
  const webview2 = [...packages.values()].find((p) => p.name === "webview2-com-sys");
  if (webview2?.version !== WEBVIEW2_CRATE_VERSION) {
    fail(
      `webview2-com-sys is ${webview2?.version ?? "missing"}, not ${WEBVIEW2_CRATE_VERSION}. ` +
        "Check the version of its x64/WebView2Loader.dll and update both constants in scripts/notices.mjs.",
    );
  }
}

function sortedPackages(packages) {
  return [...packages.values()].sort((a, b) => {
    const x = a.name.toLowerCase();
    const y = b.name.toLowerCase();
    if (x !== y) return x < y ? -1 : 1;
    return a.version < b.version ? -1 : 1;
  });
}

// Section 1 without its heading; the same on every PC, so --check can compare it.
function listLines(sorted) {
  const lines = sorted.map((p) => {
    const places = PLACES.filter((place) => p.places.has(place)).join(", ");
    return `${p.name} ${p.version} | ${p.license} | ${places}`;
  });
  lines.push("", "그 밖에 들어가는 것:");
  for (const e of EXTRAS) lines.push([e.name, e.license, e.place].join(" | "));
  return lines;
}

function licenseFiles(p) {
  const files = [];
  for (const entry of fs.readdirSync(p.dir, { withFileTypes: true })) {
    const full = path.join(p.dir, entry.name);
    // .spdx files are metadata, not license texts.
    if (entry.isFile() && LICENSE_FILE.test(entry.name) && !/\.spdx$/i.test(entry.name)) {
      files.push(full);
    }
    if (entry.isDirectory() && /^licen[sc]es?$/i.test(entry.name)) {
      for (const name of fs.readdirSync(full)) {
        const inner = path.join(full, name);
        if (fs.statSync(inner).isFile()) files.push(inner);
      }
    }
  }
  if (p.licenseFile) {
    const named = path.resolve(p.dir, p.licenseFile);
    if (fs.existsSync(named) && !files.includes(named)) files.push(named);
  }
  // A free choice that includes MIT is taken as MIT. "AND" means every part applies.
  const choosesMit = !/\bAND\b/.test(p.license) && /\bMIT\b/.test(p.license.replace(/MIT-0/g, ""));
  if (choosesMit && files.some((f) => /mit/i.test(path.basename(f)))) {
    return files.filter((f) => !/apache|zlib|unlicense|boost|bsl|cc0|0bsd|isc|bsd/i.test(path.basename(f)));
  }
  return files;
}

// The text for a package that ships none, from its original repository; null when there is none.
function storedText(p, packages) {
  const sibling = (name) => [...packages.values()].find((other) => other.name === name).dir;
  if (/webview2-rs$/.test(p.repo)) return readStored("webview2-rs.txt");
  if (/madsmtm\/objc2/.test(p.repo)) return readStored("objc2-mit.txt");
  if (p.name === "alloc-stdlib") return readStored("alloc.txt");
  if (p.name === "standardwebhooks") return readStored("swh.txt");
  // selectors is MPL-2.0 like cssparser, from the same project, which ships the text.
  if (p.name === "selectors") return readText(path.join(sibling("cssparser"), "LICENSE"));
  // The npm packages of the Tauri plugins share the license of their crates.
  if (/^@tauri-apps\/plugin-/.test(p.name)) {
    const dir = sibling("tauri-plugin-opener");
    const mit = fs.readdirSync(dir).find((name) => /^licen[sc]e.*mit/i.test(name));
    return readText(path.join(dir, mit));
  }
  return null;
}

// Identical texts (apart from spacing) are printed once, with everything they apply to.
function addText(texts, text, who) {
  const key = text.replace(/\s+/g, " ");
  if (!texts.has(key)) texts.set(key, { text, by: new Set() });
  texts.get(key).by.add(who);
}

function addPackageTexts(texts, packages) {
  const without = [];
  for (const p of packages.values()) {
    const who = `${p.name} ${p.version}`;
    const found = licenseFiles(p).map(readText).filter(Boolean);
    if (!found.length) {
      const stored = storedText(p, packages);
      if (stored) found.push(stored);
      else without.push(who);
    }
    for (const text of found) addText(texts, text, who);
  }
  if (without.length) {
    fail(`no license text for: ${without.join(", ")}. Add it to scripts/notices/ and to storedText().`);
  }
}

function unescapeHtml(html) {
  return html
    .replace(/<[^>]*>/g, "")
    .replace(/&#(\d+);/g, (_, n) => String.fromCharCode(n))
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&");
}

// The Rust toolchain lists the licenses of the standard library's dependencies in one HTML page.
function addStandardLibraryTexts(texts) {
  const sysroot = execFileSync("rustc", ["--print", "sysroot"], { encoding: "utf8" }).trim();
  const file = path.join(sysroot, "share", "doc", "rust", "COPYRIGHT-library.html");
  if (!fs.existsSync(file)) fail("COPYRIGHT-library.html is not in the Rust toolchain (rust-docs).");
  // Each package starts with this mark.
  for (const part of readText(file).split("📦").slice(1)) {
    const title = unescapeHtml(part.slice(0, 80)).trim().split(/\s/)[0];
    const match = /^(.*)-(\d[^-]*.*)$/.exec(title);
    if (!match || !STD_CRATES.includes(match[1])) continue;
    const pattern = /<summary>\s*(?:<code>)?([^<]*)(?:<\/code>)?\s*<\/summary>\s*<pre>([\s\S]*?)<\/pre>/g;
    const sections = [...part.matchAll(pattern)].map((m) => [m[1].trim(), unescapeHtml(m[2]).trim()]);
    const mit = sections.filter(([name]) => /mit|copyright|^license$|license.txt/i.test(name));
    for (const [, text] of mit.length ? mit : sections) {
      const clean = text.replace(/\r\n/g, "\n").replace(/[ \t]+$/gm, "");
      addText(texts, clean, `${match[1]} ${match[2]} (Rust 표준 라이브러리)`);
    }
  }
}

function collectTexts(packages) {
  const texts = new Map();
  addPackageTexts(texts, packages);
  for (const extra of EXTRAS) {
    for (const file of extra.files) addText(texts, readStored(file), extra.name);
  }
  addStandardLibraryTexts(texts);
  // The most shared texts first.
  return [...texts.values()].sort((a, b) => b.by.size - a.by.size);
}

// Comma-separated names in indented lines of at most 78 characters.
function wrapNames(names) {
  const lines = [];
  let line = "  ";
  for (const name of names) {
    const item = `${name}, `;
    if ((line + item).length > 78 && line.trim()) {
      lines.push(line.trimEnd());
      line = "  ";
    }
    line += item;
  }
  lines.push(line.replace(/, $/, ""));
  return lines;
}

function render(sorted, texts) {
  const out = [
    "팝써치(PopSearch) 오픈소스 고지",
    "Third-party notices for PopSearch",
    "",
    "팝써치는 아래 오픈소스를 사용합니다. 각 오픈소스에는 팝써치의 사용 조건(LICENSE)이",
    "아니라 여기에 적힌 각자의 라이선스가 적용됩니다.",
    "PopSearch includes the open-source software listed below. Each component is",
    "covered by its own license, not by the PopSearch license.",
    "",
    "라이선스를 고를 수 있는 것은 MIT가 있으면 MIT를 골랐습니다.",
    "Where a component offers a choice that includes MIT, PopSearch uses it under MIT.",
    "",
    RULE,
    LIST_TITLE,
    '   "화면"은 데스크톱 앱과 웹 버전이 함께 쓰는 화면 코드입니다.',
    RULE,
    "",
    ...listLines(sorted),
    "",
    RULE,
    "2. MPL-2.0 라이브러리의 소스 / Source code for the MPL-2.0 components",
    RULE,
    "",
    "아래 라이브러리는 고치지 않고 그대로 썼습니다. 소스는 다음 주소에서 받을 수 있습니다.",
    "These components are used unmodified. Their source code is available at:",
    "",
  ];
  for (const p of sorted.filter((p) => /MPL/.test(p.license))) {
    out.push(`${p.name} ${p.version}: https://crates.io/crates/${p.name}/${p.version}`, `  ${p.repo}`);
  }
  out.push(
    "",
    RULE,
    "3. 웹 버전 Docker 이미지에 따로 들어 있는 것",
    RULE,
    "",
    "Node.js와 Debian 패키지의 라이선스는 이미지 안의 다음 위치에 있습니다.",
    "  Node.js: /usr/local/LICENSE",
    "  Debian 패키지: /usr/share/doc/<패키지 이름>/copyright",
    "",
    "웹 버전이 쓰는 Claude Code는 이미지에 들어 있지 않고, 처음 켤 때 Anthropic이 npm에 올린 것을 내려받습니다.",
    "오픈소스가 아니라 Anthropic PBC의 소프트웨어이며 Anthropic의 약관을 따릅니다.",
    "  https://code.claude.com/docs/en/legal-and-compliance",
    "",
    RULE,
    "4. 라이선스 전문 / License texts",
    RULE,
  );
  for (const { text, by } of texts) {
    out.push("", THIN_RULE, "적용 대상 / Applies to:", ...wrapNames([...by].sort()), THIN_RULE, "", text);
  }
  return out.join("\n") + "\n";
}

// The package lines of section 1 in an existing notices file.
function listedIn(file) {
  const parts = fs.readFileSync(file, "utf8").replace(/\r\n/g, "\n").split(`${RULE}\n`);
  const at = parts.findIndex((part) => part.startsWith(LIST_TITLE));
  if (at < 0) fail(`no package list found in ${path.basename(file)}.`);
  return parts[at + 1].split("\n").filter((line) => line.includes(" | "));
}

// Only the list is compared: the Rust standard library texts differ between toolchains.
function check(sorted) {
  if (!fs.existsSync(OUTPUT)) fail("THIRD-PARTY-NOTICES.txt is missing. Run: npm run notices");
  const now = listLines(sorted).filter((line) => line.includes(" | "));
  const before = listedIn(OUTPUT);
  const added = now.filter((line) => !before.includes(line));
  const removed = before.filter((line) => !now.includes(line));
  for (const line of added) console.log(`added:   ${line}`);
  for (const line of removed) console.log(`removed: ${line}`);
  if (added.length || removed.length) fail("the list is out of date. Run: npm run notices");
  console.log(`notices: the list is up to date (${now.length} entries).`);
}

const packages = collectPackages();
checkPackages(packages);
const sorted = sortedPackages(packages);
if (process.argv.includes("--check")) {
  check(sorted);
} else {
  const texts = collectTexts(packages);
  fs.writeFileSync(OUTPUT, render(sorted, texts));
  console.log(`notices: wrote ${sorted.length} packages and ${texts.length} license texts.`);
}
