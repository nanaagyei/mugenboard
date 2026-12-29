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
        ["--accent", "--card"],
      ],
      w = {};
    const e = document.documentElement.style;
    const fld = document.getElementById("field"),
      r = fld.getBoundingClientRect();
    fld.setPointerCapture = () => {};
    for (const m of ["light", "dark"]) {
      document.documentElement.dataset.theme = m;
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
  // Light and dark
  const theme = () => p.evaluate(() => document.documentElement.dataset.theme);
  p = await mk({ colorScheme: "dark" });
  ok("light first, whatever the system says", (await theme()) === "light");
  await p.click("#cord");
  await p.waitForFunction(
    () => !document.documentElement.classList.contains("pulling") && document.documentElement.dataset.theme === "dark",
  );
  await p.waitForFunction(() => !document.documentElement.classList.contains("pulling"));
  ok(
    "the cord turns it dark, clips and pictures too",
    (await p.getAttribute("#cord", "aria-checked")) === "true" &&
      (await p.evaluate(() => document.querySelector("video").poster.includes("-dark"))) &&
      (await p.getAttribute("#linux-shot", "src")).includes("-dark"),
  );
  await p.reload();
  await p.waitForTimeout(300);
  ok("it stays dark after a reload", (await theme()) === "dark");
  ok(
    "CSS night colors match first theme",
    await p.evaluate(() => {
      const e = document.documentElement,
        names = [...e.style].filter((x) => x.startsWith("--") && x !== "--grain"),
        set = names.map((n) => e.style.getPropertyValue(n).trim());
      e.removeAttribute("style");
      return names.length > 10 && names.every((n, i) => getComputedStyle(e).getPropertyValue(n).trim() === set[i]);
    }),
  );
  await p.waitForTimeout(400);
  const tag = await p.locator("#cord .tag").boundingBox();
  await p.mouse.move(tag.x + 15, tag.y + 15);
  await p.mouse.down();
  await p.mouse.move(tag.x + 15, tag.y + 25, { steps: 3 });
  await p.mouse.up();
  await p.waitForTimeout(100);
  ok("a small tug does nothing", (await theme()) === "dark");
  await p.mouse.move(tag.x + 15, tag.y + 15);
  await p.mouse.down();
  await p.mouse.move(tag.x + 20, tag.y + 90, { steps: 5 });
  await p.mouse.up();
  await p.waitForTimeout(1500);
  ok("pulled by hand: light again, once", (await theme()) === "light");
  await p.focus("#cord");
  await p.keyboard.press("Space");
  await p.keyboard.press("Space");
  await p.keyboard.press("Space");
  await p.waitForTimeout(1800);
  ok(
    "three quick presses end dark, with nothing left over",
    (await theme()) === "dark" && !(await p.evaluate(() => document.documentElement.classList.contains("pulling"))),
  );
  ok("light and dark: no errors", !p.errs.length, p.errs.join());

  // The card's trip
  p = await mk();
  const lane = () =>
    p.evaluate(() => document.querySelector("#lanes .place").parentElement.querySelector("p").firstChild.textContent.trim());
  const log = () => p.textContent("#log");
  const mine = p.locator("#lanes .place .card");
  ok("the card isn't there before its line", await p.evaluate(() => document.querySelector("#lanes .place").matches(".empty")));
  await p.waitForFunction(() => !document.querySelector("#lanes .place").matches(".empty"), null, { timeout: 8000 });
  await p.waitForTimeout(1200);
  ok("the first line becomes a card in To Do", (await lane()) === "To Do" && (await mine.textContent()).includes("Fix the sign-up page"));
  const m = await mine.boundingBox();
  await p.mouse.move(m.x + 40, m.y + 20);
  await p.mouse.down();
  await p.mouse.move(m.x + 90, m.y + 30, { steps: 3 });
  await p.mouse.move(m.x + 230, m.y + 40, { steps: 6 });
  await p.waitForTimeout(150);
  await p.mouse.up();
  await p.waitForTimeout(900);
  ok("dragged to In Progress", (await lane()) === "In Progress" && (await log()).includes("moved it to In Progress"));
  ok("dragging selects no text", (await p.evaluate(() => getSelection().toString())) === "");
  await mine.focus();
  await p.keyboard.press("ArrowRight");
  ok("moved by key", (await lane()) === "Done");
  await p.fill("#quick-line", "Call the printer <b>now</b> !urgent mon *Merch !low #TOUR");
  await p.keyboard.press("Enter");
  await p.waitForTimeout(1500);
  ok(
    "a line of one's own, read as Quick Add does",
    (await p.textContent("#mini-title")) === "Band tour" &&
      (await mine.innerText()).replace(/\s+/g, " ").endsWith("Call the printer <b>now</b> !low Urgent Monday Merch"),
    await mine.innerText(),
  );
  await p.fill("#quick-line", "!high");
  await p.keyboard.press("Enter");
  ok("a line without a title is refused", (await mine.textContent()).includes("Call the printer"));
  const go = (s) => p.evaluate((s) => document.querySelector(s).scrollIntoView({ block: "center", behavior: "instant" }), s);
  await go("#map");
  await p.waitForTimeout(300);
  await p.click("#n2");
  ok("the second waits for the first", (await p.getAttribute("#n2", "aria-pressed")) === "false");
  await p.click("#n1");
  await p.click("#n2");
  ok("nothing in its way", (await p.textContent("[data-note=chain]")) === "Nothing in its way");
  await p.fill("#comment-text", "Yes, @Ama <img src=x>");
  await p.press("#comment-text", "Enter");
  ok("a comment, as text", (await p.locator("#comments .mine img").count()) === 0 && (await log()).includes("You commented"));
  await p.evaluate(() => {
    const a = document.getElementById("agents");
    scrollTo({ top: a.offsetTop + a.offsetHeight - innerHeight - 40, behavior: "instant" });
  });
  await p.waitForTimeout(900);
  ok("the work waits for a review", (await p.textContent("[data-note=agent]")) === "Waiting for your review");
  await p.click("#ask");
  ok("asked for changes", (await p.textContent("[data-note=agent]")) === "claude is working");
  await p.waitForTimeout(2700);
  await p.click("#accept");
  ok("accepted", (await p.textContent("[data-note=agent]")).startsWith("Accepted") && (await log()).includes("You accepted"));
  await go("#yours");
  await p.waitForTimeout(400);
  ok("the card rests in the menu's mark", await p.evaluate(() => document.documentElement.classList.contains("parked")));
  await p.evaluate(() => scrollTo({ top: 1e6, behavior: "instant" }));
  await p.waitForTimeout(400);
  ok(
    "the card lands in the large mark",
    await p.evaluate(() => document.documentElement.classList.contains("landed") && !document.querySelector(".traveler.on")),
  );
  await p.setViewportSize({ width: 800, height: 1000 });
  await p.waitForTimeout(400);
  ok(
    "a narrower window: every place has its card",
    await p.evaluate(() => !document.querySelector(".place.empty") && !document.documentElement.classList.contains("trip")),
  );
  ok(
    "every sheet has its own edge",
    await p.evaluate(() => new Set([...document.querySelectorAll(".edge")].map((e) => e.querySelector("i").style.clipPath)).size === 4),
  );
  const cutAt = async (share) => {
    await p.evaluate((share) => {
      const at = document.querySelector("[data-edge=cut]").getBoundingClientRect().top + scrollY;
      scrollTo({ top: at - innerHeight * share, behavior: "instant" });
    }, share);
    await p.waitForTimeout(500);
    return p.evaluate(() => Number(/** @type {HTMLElement} */ (document.querySelector("[data-edge=cut]")).dataset.cut));
  };
  const early = await cutAt(0.9),
    half = await cutAt(0.62),
    late = await cutAt(0.2);
  ok("the scissors follow the scroll", early < half && half < late && late === 1, [early, half, late].join());
  ok("and back", (await cutAt(0.9)) < half);
  await p.evaluate(async () => {
    for (const img of document.querySelectorAll("img")) {
      img.scrollIntoView({ behavior: "instant" });
      await img.decode();
    }
  });
  ok("the pictures load", await p.evaluate(() => [...document.querySelectorAll("img")].every((i) => i.naturalWidth > 0)));
  ok("the trip: no errors", !p.errs.length, p.errs.join());
  p = await mk({ reducedMotion: "reduce" });
  ok(
    "reduced motion: no trip, all of it there",
    await p.evaluate(
      () =>
        !document.documentElement.classList.contains("trip") &&
        !document.querySelector(".place.empty") &&
        /** @type {HTMLElement} */ (document.querySelector("[data-edge=cut]")).dataset.cut === "1" &&
        document.getElementById("term").textContent.includes("review") &&
        document.getElementById("review").checkVisibility({ opacityProperty: true, visibilityProperty: true }),
    ),
  );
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
  ok("no JavaScript: text and links there", (await href(nojs, "[data-os=mac]")).endsWith("/BUILDING.md#mac"));
  VER = "";
  p = await mk();
  ok(
    "no release: buttons lead to build steps",
    (await href(p, "[data-os=linux]")).endsWith("/BUILDING.md#linux") && (await href(p, "#hero-download")) === "#download",
  );
  ok("no release: no install steps", (await p.locator(".platforms small").count()) === 0);
  await p.evaluate(() => scrollTo({ top: 1e6, behavior: "instant" }));
  await b.close();
  srv.close();
  process.exit(bad ? 1 : 0);
})();
