// Rebuilds Ronnie's app icons from assets/icon/icon.svg:
//   assets/icon/icon.png   (1024 px, Linux, notifications, macOS dock badge)
//   assets/icon/ronnie.ico (16 to 256 px, Windows)
//   assets/icon/Ronnie.icns (32 to 1024 px, macOS)
//
// Each size is drawn from the SVG itself by a headless Chrome or Edge, so the
// small ones stay sharp instead of being shrunk from the big one.
//
//   node scripts/make-icon.mjs            (finds Chrome or Edge)
//   BROWSER=/path/to/chrome node scripts/make-icon.mjs

import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1");
const dir = join(root, "assets", "icon");
const svg = readFileSync(join(dir, "icon.svg"), "utf8");

const browsers = [
  process.env.BROWSER,
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
];
const browser = browsers.find((b) => b && existsSync(b));
if (!browser) throw new Error("No Chrome or Edge found: set BROWSER to one.");

const sizes = [16, 24, 32, 48, 64, 128, 256, 512, 1024];

// One page draws the SVG on a canvas at every size and prints the PNGs.
const page = `<!doctype html><body><script>
const img = new Image();
img.onload = () => {
  const out = {};
  for (const n of ${JSON.stringify(sizes)}) {
    const c = document.createElement("canvas");
    c.width = c.height = n;
    const g = c.getContext("2d");
    g.imageSmoothingQuality = "high";
    g.drawImage(img, 0, 0, n, n);
    out[n] = c.toDataURL("image/png").split(",")[1];
  }
  const pre = document.createElement("pre");
  pre.id = "out";
  pre.textContent = JSON.stringify(out);
  document.body.append(pre);
};
img.src = "data:image/svg+xml;base64,${Buffer.from(svg).toString("base64")}";
</script></body>`;

const work = mkdtempSync(join(tmpdir(), "ronnie-icon-"));
try {
  const html = join(work, "icon.html");
  writeFileSync(html, page);
  const dom = execFileSync(
    browser,
    ["--headless=new", "--disable-gpu", "--virtual-time-budget=10000", "--dump-dom", `--user-data-dir=${work}`, "file:///" + html.replace(/\\/g, "/")],
    { encoding: "utf8", maxBuffer: 64 << 20 },
  );
  const json = dom.match(/<pre id="out">(.*?)<\/pre>/s)?.[1];
  if (!json) throw new Error("The browser drew no icon.");
  const png = Object.fromEntries(Object.entries(JSON.parse(json)).map(([n, b]) => [n, Buffer.from(b, "base64")]));

  writeFileSync(join(dir, "icon.png"), png[1024]);

  // ICO: a directory of PNG images.
  const icoSizes = [16, 24, 32, 48, 64, 128, 256];
  const head = Buffer.alloc(6 + 16 * icoSizes.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(icoSizes.length, 4);
  let offset = head.length;
  icoSizes.forEach((n, i) => {
    const e = 6 + 16 * i;
    head[e] = head[e + 1] = n % 256;
    head.writeUInt16LE(1, e + 4);
    head.writeUInt16LE(32, e + 6);
    head.writeUInt32LE(png[n].length, e + 8);
    head.writeUInt32LE(offset, e + 12);
    offset += png[n].length;
  });
  writeFileSync(join(dir, "ronnie.ico"), Buffer.concat([head, ...icoSizes.map((n) => png[n])]));

  // ICNS: PNG entries, plain and @2x.
  const icns = [["ic11", 32], ["ic12", 64], ["ic07", 128], ["ic13", 256], ["ic08", 256], ["ic14", 512], ["ic09", 512], ["ic10", 1024]];
  const parts = icns.map(([type, n]) => {
    const h = Buffer.alloc(8);
    h.write(type, 0, "ascii");
    h.writeUInt32BE(8 + png[n].length, 4);
    return Buffer.concat([h, png[n]]);
  });
  const top = Buffer.alloc(8);
  top.write("icns", 0, "ascii");
  top.writeUInt32BE(8 + parts.reduce((s, p) => s + p.length, 0), 4);
  writeFileSync(join(dir, "Ronnie.icns"), Buffer.concat([top, ...parts]));

  console.log("icon.png, ronnie.ico and Ronnie.icns rebuilt from icon.svg");
} finally {
  rmSync(work, { recursive: true, force: true });
}
