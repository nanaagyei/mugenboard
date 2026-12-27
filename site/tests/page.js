// Opens the page in a real browser and checks what people do with it: `npm run page` (after
// `npm ci && npx playwright install chromium`). Prints PASS or FAIL for each check.
import { once } from "node:events";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";
const root = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
// The page's files by address, read from the folder once, so only they can be asked for.
const files = new Map(
  fs
    .readdirSync(root, { recursive: true, withFileTypes: true })
    .filter((f) => f.isFile() && !f.parentPath.includes("tests"))
    .map((f) => path.join(f.parentPath, f.name))
    .map((f) => ["/" + path.relative(root, f).split(path.sep).join("/"), f]),
);
const T = {
  ".html": "text/html",
  ".css": "text/css",
  ".js": "text/javascript",
  ".woff2": "font/woff2",
  ".mp4": "video/mp4",
  ".jpg": "image/jpeg",
  ".png": "image/png",
  ".svg": "image/svg+xml",
};
let VER = "0.3.0",
  bad = 0;
const ok = (n, v, x = "") => {
  console.log(v ? "PASS" : "FAIL", n, x);
  if (!v) bad++;
};
(async () => {
  const srv = http
    .createServer((q, r) => {
      const f = files.get(q.url.split("?")[0].replace(/\/$/, "/index.html"));
      if (!f) {
        ok("found " + q.url, false);
        r.writeHead(404);
        return r.end();
      }
      let b = fs.readFileSync(f);
      if (f.endsWith("facts.js")) b = String(b).replace('version: ""', 'version: "' + VER + '"');
      r.writeHead(200, { "content-type": T[path.extname(f)] || "text/plain" });
      r.end(b);
    })
    .listen(0, "localhost");
  await once(srv, "listening");
  const url = "http://localhost:" + srv.address().port + "/",
    b = await chromium.launch();
  const mk = async (o = {}) => {
    const c = await b.newContext({
      viewport: { width: 1440, height: 1000 },
      userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X) Chrome/130",
      permissions: ["clipboard-read", "clipboard-write"],
      ...o,
    });
    const p = await c.newPage();
    p.ext = [];
    p.errs = [];
    p.on("pageerror", (e) => p.errs.push(e.message));
    p.on("request", (r) => {
      if (!r.url().startsWith(url) && !r.url().startsWith("data:")) p.ext.push(r.url());
    });
    await p.goto(url);
    await p.waitForTimeout(300);
    return p;
  };
  const v = (p, n) => p.evaluate((n) => document.documentElement.style.getPropertyValue(n), n),
    href = (p, s) => p.getAttribute(s, "href");
  let p = await mk();
  ok("no third-party requests", !p.ext.length, p.ext.join());
  // first paint equals the script's own colours
  ok(
    "CSS defaults match first theme",
    (await p.evaluate(() => {
      const e = document.documentElement,
        set = e.style.cssText,
        n = [...e.style].filter((x) => x.startsWith("--"));
      const a = n.map((x) => e.style.getPropertyValue(x).trim());
      e.style.cssText = "";
      const d = n.map((x) => getComputedStyle(e).getPropertyValue(x).trim());
      e.style.cssText = set;
      const diff = n.filter((x, i) => a[i].replace(/0+$/, "") !== d[i].replace(/0+$/, ""));
      return diff.map((x) => x + ": " + a[n.indexOf(x)] + " vs " + d[n.indexOf(x)]).join("; ");
    })) === "",
    "",
  );
  const g = await v(p, "--deep");
  const f = await p.locator("#field").boundingBox();
  const hd = await p.locator(".ed-handle").first().boundingBox();
  await p.mouse.move(hd.x + 20, hd.y + 20);
  await p.mouse.down();
  await p.mouse.move(f.x + f.width * 0.8, f.y + 40, { steps: 6 });
  await p.mouse.up();
  ok("dragging a color recolors the page", g !== (await v(p, "--deep")));
  ok("no text selected", (await p.evaluate(() => getSelection().toString())) === "");
  await p.click("#add");
  ok("add a color", (await p.locator(".ed-handle").count()) === 3);
  await p.click("#remove");
  ok("remove a color", (await p.locator(".ed-handle").count()) === 2);
  let q = await v(p, "--main");
  await p.locator("#field").focus();
  await p.keyboard.press("ArrowRight");
  await p.keyboard.press("ArrowRight");
  ok("arrow keys turn the selected color", q !== (await v(p, "--main")));
  q = await v(p, "--grain");
  await p.locator("#dial").focus();
  await p.keyboard.press("ArrowUp");
  ok("grain by key", q !== (await v(p, "--grain")));
  await p.click("#swatches button:nth-child(2)");
  const kept = await v(p, "--deep");
  await p.click("#spaces button:nth-child(2)");
  ok("project switch", (await p.textContent("#mini-title")) === "Band tour" && kept !== (await v(p, "--deep")));
  await p.click("#spaces button:nth-child(1)");
  ok("edits stay with their project", kept === (await v(p, "--deep")));
  await p.locator("#spaces button").first().focus();
  await p.keyboard.press("ArrowRight");
  ok("project by arrow key", (await p.textContent("#mini-title")) === "Band tour");
  await p.click("[data-mode=dark]");
  ok(
    "dark changes the window, page stays light",
    await p.evaluate(
      () =>
        document.getElementById("mini").hasAttribute("data-dark") &&
        document.documentElement.dataset.theme === "light" &&
        document.querySelector("video").poster.includes("-light"),
    ),
  );
  ok(
    "every menu link leads to its own section",
    await p.evaluate(() =>
      [...document.querySelectorAll('a[href^="#"]')]
        .filter((a) => a.hash !== "#")
        .every((a) => {
          const f = document.querySelectorAll('[id="' + a.hash.slice(1) + '"]');
          return f.length === 1 && f[0].matches("section,header,main,div,footer,article");
        }),
    ),
  );
  ok("hero download", (await href(p, "#hero-download")).endsWith("/latest/download/Mugen.dmg"));
  ok("own system leads", (await p.locator(".platforms .own").getAttribute("data-platform")) === "mac");
  for (const [o, e] of [
    ["windows", "Mugen-windows-x64.zip"],
    ["windowsArm", "Mugen-windows-arm64.zip"],
    ["linux", "Mugen-linux-x86_64.tar.gz"],
  ])
    ok("link " + o, (await href(p, `[data-os=${o}]`)).endsWith(e));
  await p.click("#copy");
  ok("copy", (await p.evaluate(() => navigator.clipboard.readText())) === "claude mcp add mugen -- mugen mcp");
  // contrast over many themes, both modes
  const c = await p.evaluate(() => {
    const L = (s) => {
        const [r, g, b] = s.match(/[\d.]+/g).map((x) => ((x /= 255) <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4));
        return 0.2126 * r + 0.7152 * g + 0.0722 * b;
      },
      C = (a, b) => {
        a = L(a);
        b = L(b);
        return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
      };
    const pairs = [
        ["--ink", "--ground"],
        ["--text", "--ground"],
        ["--accent", "--ground"],
        ["--on-deep", "--deep"],
        ["--main", "--deep"],
        ["--on-main", "--main"],
        ["--text", "--paper"],
        ["--text", "--card"],
        ["--accent", "--paper"],
        ["--ink", "--f1"],
        ["--ink", "--f2"],
        ["--ink", "--f3"],
      ],
      w = {};
    const e = document.documentElement.style;
    const fld = document.getElementById("field"),
      r = fld.getBoundingClientRect();
    fld.setPointerCapture = () => {};
    for (const m of ["light", "dark"]) {
      document.querySelector(`[data-mode=${m}]`).click();
      for (let i = 0; i < 300; i++) {
        for (const t of ["pointerdown", "pointerup"])
          fld.dispatchEvent(
            new PointerEvent(t, { pointerId: 1, clientX: r.left + Math.random() * r.width, clientY: r.top + Math.random() * r.height }),
          );
        if (i % 40 === 0) document.getElementById("ed-next").click();
        if (i % 5 === 0) {
          const s = document.querySelectorAll("#swatches button");
          s[i % s.length].click();
        }
        for (const [a, b] of pairs) {
          const k = a + " on " + b,
            x = C(e.getPropertyValue(a), e.getPropertyValue(b));
          w[k] = Math.min(w[k] ?? 99, x);
        }
      }
    }
    return w;
  });
  ok(
    "italics only in the first and last headings",
    await p.evaluate(() => [...document.querySelectorAll("em")].map((e) => e.parentElement.closest(".hero,.get")).every(Boolean)),
  );
  ok("no old icon", !(await p.evaluate(() => document.documentElement.outerHTML.includes("columns-"))));
  for (const [k, x] of Object.entries(c)) ok("contrast " + k, x >= 4.5, x.toFixed(1));
  ok("no errors", !p.errs.length, p.errs.join());
  p = await mk({ reducedMotion: "reduce" });
  ok("reduced motion: clips still", await p.evaluate(() => [...document.querySelectorAll("video")].every((v) => !v.currentSrc)));
  for (const [w, h] of [
    [320, 640],
    [390, 844],
    [768, 1024],
    [844, 390],
    [1024, 768],
    [2200, 1200],
  ]) {
    p = await mk({ viewport: { width: w, height: h }, isMobile: w < 900, hasTouch: w < 900, userAgent: "iPhone Mobile" });
    const z = await p.evaluate(() => {
      const R = (s) => document.querySelector(s).getBoundingClientRect(),
        e = R("#editor"),
        s = R("#spaces");
      return {
        over: document.documentElement.scrollWidth - innerWidth,
        vw: innerWidth,
        ed: [e.left, e.right],
        hidden: !(e.left > s.right || e.top > s.bottom || e.right < s.left),
      };
    });
    ok(`fits ${w}x${h}`, z.over <= 0 && z.vw === w && z.ed[0] >= 0 && z.ed[1] <= w && !z.hidden, JSON.stringify(z));
  }
  const nojs = await (await b.newContext({ javaScriptEnabled: false })).newPage();
  await nojs.goto(url);
  ok("no JavaScript: text and links there", (await href(nojs, "[data-os=mac]")).endsWith("#build-from-source"));
  VER = "";
  p = await mk();
  ok(
    "no release: buttons lead to build steps",
    (await href(p, "[data-os=linux]")).endsWith("#build-from-source-2") && (await href(p, "#hero-download")) === "#download",
  );
  ok("no release: no install steps", (await p.locator(".platforms small").count()) === 0);
  await p.evaluate(() => scrollTo({ top: 1e6, behavior: "instant" }));
  await b.close();
  srv.close();
  process.exit(bad ? 1 : 0);
})();
