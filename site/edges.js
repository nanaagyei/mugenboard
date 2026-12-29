// Where two sections meet. Each section is a sheet of paper: this tears, cuts, and shades their edges,
// and lets the paper give way to the pointer, the scroll, and the card as it passes (trip.js).
(() => {
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
  const HEIGHT = 84;
  /** The same "random" number for a place each time, so an edge keeps its shape. */
  const rough = (n) => {
    const v = Math.sin(n * 127.1 + 11.7) * 43758.5453;
    return v - Math.floor(v);
  };
  const noise = (x, size, seed) => {
    const i = Math.floor(x / size),
      t = x / size - i,
      s = t * t * (3 - 2 * t);
    return rough(i + seed) * (1 - s) + rough(i + 1 + seed) * s;
  };
  // How far each edge reaches from its section at x, in pixels.
  const SHAPES = {
    torn: { step: 5, at: (x) => 20 + noise(x, 120, 3) * 26 + noise(x, 26, 40) * 10 + noise(x, 7, 90) * 5 },
    zigzag: { step: 15, at: (x) => (Math.round(x / 15) % 2 ? 36 : 16) },
    arches: { step: 4, at: (x) => 10 + Math.abs(Math.sin((x / 68) * Math.PI)) ** 0.55 * 40 },
    cut: { step: 8, at: (x) => 36 + Math.sin(x / 95) * 11 + Math.sin(x / 41 + 1) * 5 },
  };
  const layer = (parent, name) => {
    const el = document.createElement("i");
    el.className = name;
    parent.append(el);
    return el;
  };

  const edges = /** @type {HTMLElement[]} */ ([...document.querySelectorAll(".edge")]).map((el) => {
    const kind = el.dataset.edge;
    const fibre = kind === "torn" ? layer(el, "fibre") : null;
    const strip = kind === "cut" ? layer(el, "strip") : null;
    const sheet = layer(el, "sheet");
    let guide = null,
      scissors = null;
    if (kind === "cut") {
      el.insertAdjacentHTML(
        "beforeend",
        `<svg class="guide"><path/></svg><svg class="scissors" viewBox="0 0 74 50"><g fill="none" stroke="currentColor" stroke-width="5" stroke-linecap="round"><g data-blade="1"><circle cx="11" cy="38" r="8"/><path d="M18 33 70 22"/></g><g data-blade="-1"><circle cx="11" cy="12" r="8"/><path d="M18 17 70 28"/></g></g></svg>`,
      );
      guide = el.querySelector(".guide path");
      scissors = /** @type {SVGElement} */ (el.querySelector(".scissors"));
    } else el.classList.add("lit");
    // The paper as a row of springs that pull at each other.
    return {
      el,
      kind,
      up: el.classList.contains("above"),
      ...SHAPES[kind],
      fibre,
      strip,
      sheet,
      guide,
      scissors,
      width: 0,
      y: [],
      v: [],
      cut: still ? 1 : 0,
      near: false,
      stale: true,
    };
  });
  const NODE = 40;
  const bend = (e, x) => {
    const i = x / NODE,
      n = Math.floor(i),
      t = i - n,
      s = t * t * (3 - 2 * t);
    return (e.y[n] ?? 0) * (1 - s) + (e.y[n + 1] ?? 0) * s;
  };
  const reach = (e, x) => clamp(e.at(x) + bend(e, x) * (e.up ? -1 : 1), 2, HEIGHT - 2);

  function draw(e) {
    const W = e.width,
      far = (r) => (e.up ? HEIGHT - r : r),
      // Past the box, so that no half-covered row of pixels shows where the sheet begins.
      base = far(-4);
    const outline = (to, more = (_) => 0) => {
      let d = "";
      for (let x = 0; x < to; x += e.step) d += `L${x} ${far(reach(e, x) + more(x)).toFixed(1)}`;
      return `${d}L${to.toFixed(1)} ${far(reach(e, to) + more(to)).toFixed(1)}`;
    };
    if (e.kind !== "cut") {
      e.sheet.style.clipPath = `path("M0 ${base}${outline(W)}L${W} ${base}Z")`;
      if (e.fibre) e.fibre.style.clipPath = `path("M0 0${outline(W, (x) => 3 + noise(x, 17, 200) * 9)}L${W} 0Z")`;
      return;
    }
    // Left of the scissors the sheet is cut and its strip hangs down; right of them it is whole.
    const at = e.cut * W,
      y = reach(e, at);
    e.el.dataset.cut = String(Number(e.cut.toFixed(3)));
    e.sheet.style.clipPath = `path("M0 -4${outline(at)}L${at} ${e.cut < 1 ? HEIGHT : y}L${W} ${e.cut < 1 ? HEIGHT : y}L${W} -4Z")`;
    const loose = !still && e.cut > 0;
    const fall = clamp((e.cut - 0.86) / 0.14, 0, 1);
    e.strip.style.clipPath = `path("M0 ${HEIGHT}${outline(at)}L${at} ${HEIGHT}Z")`;
    e.strip.style.transformOrigin = `${at}px ${y}px`;
    e.strip.style.transform = `translateY(${4 + fall * fall * 190}px) rotate(${-Math.min(5, (Math.atan(52 / Math.max(at, 1)) * 180) / Math.PI) - fall * 3}deg)`;
    e.strip.style.opacity = loose ? String(1 - fall) : "0";
    e.guide.setAttribute("d", e.cut < 1 ? `M${at} ${y}${outlineFrom(e, at)}` : "");
    const slope = (Math.atan2(e.at(at + 12) - e.at(at - 12), 24) * 180) / Math.PI;
    e.scissors.style.transform = `translate(${at}px, ${y}px) rotate(${slope}deg)`;
    e.scissors.style.opacity = loose ? String(1 - clamp((e.cut - 0.97) / 0.03, 0, 1)) : still ? "0" : "1";
    const open = still ? 0 : Math.abs(Math.sin(e.cut * W * 0.022)) * 15;
    for (const blade of e.scissors.querySelectorAll("[data-blade]"))
      blade.setAttribute("transform", `rotate(${open * Number(blade.getAttribute("data-blade")) * -1} 44 25)`);
  }
  function outlineFrom(e, from) {
    let d = "";
    for (let x = Math.ceil(from / e.step) * e.step; x <= e.width; x += e.step) d += `L${x} ${e.at(x).toFixed(1)}`;
    return d;
  }

  // Pencil shading between two sections on the same sheet: one line, back and forth, as a hand does it.
  const hatches = [...document.querySelectorAll(".hatch")].map((svg, n) => ({ svg, path: svg.querySelector("path"), n }));
  function shade({ svg, path, n }) {
    const { width: w, height: h } = svg.getBoundingClientRect();
    let d = "";
    for (let i = 0, x = 0; x < w - 26; i++, x += 7 + rough(i + n * 50) * 4) {
      const low = i % 2;
      const swell = 0.55 + 0.45 * Math.sin((x / w) * Math.PI);
      const y = h / 2 + (low ? 1 : -1) * (h / 2) * swell * (0.75 + rough(i * 3 + n) * 0.25);
      d += `${i ? "L" : "M"}${(x + (low ? 0 : 24)).toFixed(1)} ${y.toFixed(1)}`;
    }
    path.setAttribute("d", d);
    const length = path.getTotalLength();
    path.style.strokeDasharray = still ? "" : String(length);
    return length;
  }

  function measure() {
    for (const e of edges) {
      e.width = e.el.clientWidth;
      const count = Math.ceil(e.width / NODE) + 2;
      e.y = Array(count).fill(0);
      e.v = Array(count).fill(0);
      draw(e);
    }
  }
  measure();
  // The grain of a section's lower edge goes on where the section's own stops.
  const grain = new ResizeObserver(() => {
    for (const e of edges) if (!e.up) e.el.style.setProperty("--seam", `${2 - e.el.parentElement.getBoundingClientRect().height}px`);
  });
  for (const e of edges) grain.observe(e.el.parentElement);
  const lengths = hatches.map(shade);
  addEventListener("resize", () => {
    measure();
    hatches.forEach((hatch, i) => {
      lengths[i] = shade(hatch);
    });
  });
  if (still) return;

  for (const e of edges)
    if (e.kind === "cut")
      ScrollTrigger.create({
        trigger: e.el,
        start: "top 92%",
        end: "top 34%",
        scrub: true,
        onUpdate: ({ progress }) => {
          e.cut = progress;
          e.stale = true;
        },
        onRefresh: ({ progress }) => {
          e.cut = progress;
          e.stale = true;
        },
      });
  hatches.forEach(({ svg, path }, i) => {
    const show = ({ progress }) => {
      path.style.strokeDashoffset = String(lengths[i] * (1 - progress));
    };
    path.style.strokeDashoffset = String(lengths[i]);
    ScrollTrigger.create({ trigger: svg, start: "top 90%", end: "top 45%", onUpdate: show, onRefresh: show });
  });

  // Moving ----------------------------------------------------------------------------
  const pointer = { x: -999, y: -999 };
  addEventListener("pointermove", (e) => Object.assign(pointer, { x: e.clientX, y: e.clientY }), { passive: true });
  document.addEventListener("pointerleave", () => Object.assign(pointer, { x: -999, y: -999 }));
  const seen = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) edges.find((e) => e.el === target).near = isIntersecting;
  });
  for (const e of edges) seen.observe(e.el);
  const traveler = document.getElementById("traveler");
  let last = scrollY;
  gsap.ticker.add(() => {
    const moved = clamp(scrollY - last, -90, 90);
    last = scrollY;
    const near = edges.filter((e) => e.near || e.stale);
    if (!near.length) return;
    const card = traveler.classList.contains("on") ? traveler.getBoundingClientRect() : null;
    const boxes = near.map((e) => e.el.getBoundingClientRect());
    near.forEach((e, k) => {
      const box = boxes[k];
      const line = box.top + (e.up ? HEIGHT - 28 : 28);
      let energy = 0;
      const y = e.y,
        v = e.v;
      for (let i = 0; i < y.length; i++) {
        const x = box.left + i * NODE;
        let push = -moved * 0.045 * (0.6 + 0.8 * rough(i));
        // The pointer and the card press the paper away from themselves.
        const dx = x - pointer.x,
          dy = line - pointer.y;
        if (Math.abs(dy) < 70 && Math.abs(dx) < 130) push += (dy >= 0 ? 1 : -1) * 3 * (1 - Math.abs(dx) / 130) * (1 - Math.abs(dy) / 70);
        if (card && x > card.left - 30 && x < card.right + 30 && card.top < line + 20 && card.bottom > line - 20)
          push += (card.top + card.height / 2 < line ? 1 : -1) * 3.2;
        const pull = ((y[i - 1] ?? y[i]) + (y[i + 1] ?? y[i]) - 2 * y[i]) * 0.16;
        v[i] = (v[i] + push - y[i] * 0.075 + pull) * 0.86;
      }
      for (let i = 0; i < y.length; i++) {
        y[i] = clamp(y[i] + v[i], -26, 26);
        energy += Math.abs(v[i]) + Math.abs(y[i]) * 0.1;
      }
      if (energy > 0.2 || e.stale) draw(e);
      e.stale = false;
    });
  });
})();
