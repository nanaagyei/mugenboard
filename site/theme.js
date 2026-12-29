// The theme editor from the app, working on the page: the same math as ThemeEditor.swift and
// SpaceTheme.swift. The small window wears the theme as the app does, and the page takes its own
// colors from it, worked out in OKLCH so text keeps its contrast whatever the hue. Light
// or dark in the editor is the window's own look, as in the app; the page has its own switch (night.js).
(() => {
  const root = document.getElementById("themes");
  const mini = document.getElementById("mini");
  const bg = /** @type {HTMLElement} */ (mini.querySelector(".mini-bg"));
  const grainLayer = /** @type {HTMLElement} */ (mini.querySelector(".mini-grain"));
  const field = document.getElementById("field");
  const canvas = /** @type {HTMLCanvasElement} */ (document.getElementById("dots"));
  const wave = document.getElementById("wave");
  const thumb = document.getElementById("thumb");
  const dial = document.getElementById("dial");
  const addButton = /** @type {HTMLButtonElement} */ (document.getElementById("add"));
  const removeButton = /** @type {HTMLButtonElement} */ (document.getElementById("remove"));
  const swatches = document.getElementById("swatches");
  const editor = document.getElementById("editor");
  const spaces = document.getElementById("spaces");
  /** @type {HTMLButtonElement[]} */
  const modeButtons = [...root.querySelectorAll("[data-mode]")].map((b) => /** @type {HTMLButtonElement} */ (b));
  const systemDark = matchMedia("(prefers-color-scheme: dark)");

  const PRESETS = [
    ["#E5484D", "#F76B15", "#FFC53D", "#46A758", "#12A594", "#0090FF", "#3E63DD", "#8E4EC6", "#D6409F"],
    ["#F4C2C2", "#F8D5B5", "#F6E7A8", "#C8E6C0", "#B8E3DC", "#BBD8F2", "#C9C8F2", "#DCC6EE", "#F1C4DD"],
    ["#FFFFFF", "#E4E4E4", "#C4C4C4", "#9C9C9C", "#747474", "#4E4E4E", "#2C2C2C", "#000000"],
  ];

  // Each project has a theme, as in the app; edits stay with the project they were made in.
  const GREEN = "#46a758",
    RED = "#e5484d",
    BLUE = "#3e8fe0",
    GOLD = "#e2a336",
    PINK = "#d6409f";
  const PROJECTS = [
    {
      name: "Community garden",
      key: "GDN",
      handles: [
        { h: 0.43, s: 0.62, b: 0.8 },
        { h: 0.125, s: 0.6, b: 0.96 },
      ],
      intensity: 0.7,
      grain: 0.3,
      labels: [
        ["Planting", GREEN],
        ["Money", GOLD],
        ["Events", PINK],
      ],
      lanes: [
        ["Backlog", ["Ask the school about compost", 2], ["Paint the tool shed", 0]],
        ["To Do", ["Order tomato seedlings", 0], ["Send the spring newsletter", 2], ["Renew the water permit", 1]],
        ["In Progress", ["Build two raised beds", 0], ["Plan the open day", 2]],
        ["Done", ["Choose the seed list", 0], ["Collect plot fees", 1]],
      ],
    },
    {
      name: "Band tour",
      key: "TOUR",
      handles: [
        { h: 0.99, s: 0.66, b: 0.9 },
        { h: 0.075, s: 0.62, b: 0.97 },
      ],
      intensity: 0.75,
      grain: 0.45,
      labels: [
        ["Venues", RED],
        ["Travel", BLUE],
        ["Merch", GOLD],
      ],
      lanes: [
        ["Backlog", ["Find a support act", 0], ["Try a new poster", 2]],
        ["To Do", ["Book the van", 1], ["Print fifty shirts", 2]],
        ["In Progress", ["Confirm the Lisbon date", 0], ["Write the set list", 0], ["Share the packing list", 1]],
        ["Done", ["Sign the first venue", 0]],
      ],
    },
    {
      name: "Thesis",
      key: "THS",
      handles: [
        { h: 0.6, s: 0.62, b: 0.9 },
        { h: 0.5, s: 0.42, b: 0.93 },
      ],
      intensity: 0.65,
      grain: 0.15,
      labels: [
        ["Writing", BLUE],
        ["Reading", GREEN],
        ["Lab", PINK],
      ],
      lanes: [
        ["Backlog", ["Draft the conclusion", 0]],
        ["To Do", ["Redraw figure three", 2], ["Read the two new papers", 1], ["Fix the references", 0]],
        ["In Progress", ["Write chapter four", 0]],
        ["Done", ["Repeat the second trial", 2], ["Outline every chapter", 0], ["Book the lab", 2]],
      ],
    },
  ];
  const state = { project: 0, handles: [], selected: 0, mode: "light", intensity: 0, grain: 0, page: 0 };

  // Color math -----------------------------------------------------------------
  const rgb = ({ h, s, b }) => {
    const i = Math.floor(h * 6),
      f = h * 6 - i,
      p = b * (1 - s),
      q = b * (1 - f * s),
      t = b * (1 - (1 - f) * s);
    return [
      [b, t, p],
      [q, b, p],
      [p, b, t],
      [p, q, b],
      [t, p, b],
      [b, p, q],
    ][((i % 6) + 6) % 6].map((v) => Math.round(v * 255));
  };
  const css = (c, a = 1) => `rgba(${rgb(c).join(", ")}, ${a})`;
  const hsbOf = (hex) => {
    const n = parseInt(hex.slice(1), 16);
    const [r, g, b] = [(n >> 16) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
    const max = Math.max(r, g, b),
      d = max - Math.min(r, g, b);
    let h = 0;
    if (d) h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    return { h: (h / 6 + 1) % 1, s: max ? d / max : 0, b: max };
  };
  const lin = (v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  const gam = (v) => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);
  const oklchOf = (c) => {
    const [r, g, b] = rgb(c).map(lin);
    const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
      B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    return { c: Math.hypot(A, B), h: Math.atan2(B, A) };
  };
  /** An OKLCH color as rgb(), with only as much chroma as the screen can show. */
  const ok = (L, C, h) => {
    for (; ; C -= 0.004) {
      const A = Math.max(0, C) * Math.cos(h),
        B = Math.max(0, C) * Math.sin(h);
      const l = (L + 0.3963377774 * A + 0.2158037573 * B) ** 3,
        m = (L - 0.1055613458 * A - 0.0638541728 * B) ** 3,
        s = (L - 0.0894841775 * A - 1.291485548 * B) ** 3;
      const out = [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
      ];
      if (C <= 0 || out.every((v) => v > -0.0005 && v < 1.0005))
        return `rgb(${out.map((v) => Math.round(gam(Math.min(1, Math.max(0, v))) * 255)).join(", ")})`;
    }
  };
  /** The page's colors for a theme. Lightness is fixed per role; the theme gives hue and strength. */
  function pageColors(handles, intensity, grain) {
    const [a, b = a, c = b] = handles.map(oklchOf).map(({ c, h }) => ({ h, k: Math.min(1, c / 0.13) * (0.45 + 0.55 * intensity) }));
    const at = (L, C, t) => ok(L, C * t.k, t.h);
    const third = c.h === b.h ? { h: (a.h + b.h) / 2, k: a.k } : c;
    if (root.ownerDocument.documentElement.dataset.theme === "dark")
      return {
        "--ground": at(0.29, 0.05, a),
        "--deep": at(0.215, 0.05, a),
        "--on-deep": at(0.95, 0.015, a),
        "--main": at(0.8, 0.13, b),
        "--on-main": at(0.22, 0.05, b),
        "--paper": at(0.19, 0.02, a),
        "--card": at(0.255, 0.022, a),
        "--ink": at(0.955, 0.012, a),
        "--text": at(0.83, 0.02, a),
        "--line": at(0.37, 0.025, a),
        "--accent": at(0.84, 0.12, a),
        "--f1": at(0.35, 0.065, a),
        "--f2": at(0.36, 0.065, b),
        "--f3": at(0.35, 0.065, third),
        "--grain": (grain * 0.3).toFixed(3),
      };
    return {
      "--ground": at(0.925, 0.06, a),
      "--deep": at(0.33, 0.115, a),
      "--on-deep": at(0.97, 0.012, a),
      "--main": at(0.86, 0.15, b),
      "--on-main": at(0.24, 0.05, b),
      "--paper": at(0.985, 0.006, a),
      "--card": "rgb(255, 255, 255)",
      "--ink": at(0.23, 0.04, a),
      "--text": at(0.4, 0.03, a),
      "--line": at(0.89, 0.02, a),
      "--accent": at(0.46, 0.14, a),
      "--f1": at(0.86, 0.085, a),
      "--f2": at(0.89, 0.1, b),
      "--f3": at(0.86, 0.085, third),
      "--grain": (grain * 0.3).toFixed(3),
    };
  }
  const size = () => ({ w: field.clientWidth, h: field.clientHeight });
  const radiusOf = ({ w, h }) => Math.min(w, h) / 2 - 18;
  // The angle around the center picks the hue, the distance from it the saturation.
  const hsbAt = (x, y, sz) => {
    const dx = x - sz.w / 2,
      dy = y - sz.h / 2;
    let h = Math.atan2(dy, dx) / (2 * Math.PI);
    if (h < 0) h += 1;
    return { h, s: Math.min(1, Math.hypot(dx, dy) / radiusOf(sz)), b: 0.9 };
  };
  const pointOf = (c, sz) => {
    const a = c.h * 2 * Math.PI,
      r = c.s * radiusOf(sz);
    return { x: sz.w / 2 + Math.cos(a) * r, y: sz.h / 2 + Math.sin(a) * r };
  };

  // Drawing ----------------------------------------------------------------------
  function drawDots() {
    const sz = size(),
      scale = devicePixelRatio || 1;
    canvas.width = sz.w * scale;
    canvas.height = sz.h * scale;
    const ctx = canvas.getContext("2d");
    ctx.scale(scale, scale);
    for (let y = 5.5; y < sz.h; y += 11) {
      for (let x = 5.5; x < sz.w; x += 11) {
        ctx.fillStyle = css(hsbAt(x, y, sz), 0.6);
        ctx.beginPath();
        ctx.arc(x, y, 1.15, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  }

  const handleEls = [];
  function render() {
    const sz = size();
    while (handleEls.length < state.handles.length) {
      const el = document.createElement("i");
      el.className = "ed-handle";
      field.append(el);
      handleEls.push(el);
    }
    while (handleEls.length > state.handles.length) handleEls.pop().remove();
    state.handles.forEach((c, i) => {
      const el = handleEls[i],
        at = pointOf(c, sz),
        d = i === 0 ? 40 : 28;
      Object.assign(el.style, { left: `${at.x}px`, top: `${at.y}px`, width: `${d}px`, height: `${d}px`, background: css(c) });
      el.toggleAttribute("data-selected", i === state.selected);
    });
    addButton.disabled = state.handles.length >= 3;
    removeButton.disabled = state.handles.length <= 1;
    thumb.style.left = `${8 + state.intensity * (wave.clientWidth - 16)}px`;
    wave.setAttribute("aria-valuenow", String(Math.round(state.intensity * 100)));
    dial.style.setProperty("--turn", `${state.grain * 300 - 150}deg`);
    dial.setAttribute("aria-valuenow", String(Math.round(state.grain * 100)));
    for (const b of modeButtons) {
      b.setAttribute("aria-checked", String(b.dataset.mode === state.mode));
      b.tabIndex = b.dataset.mode === state.mode ? 0 : -1;
    }

    // The window, as SpaceTheme draws it: a base as solid as the intensity, the gradient over it.
    const dark = state.mode === "auto" ? systemDark.matches : state.mode === "dark";
    const stops = state.handles.length === 1 ? [state.handles[0], state.handles[0]] : state.handles;
    const strength = (0.25 + 0.55 * state.intensity) * (dark ? 0.8 : 1);
    const base = `rgba(${dark ? "33, 33, 36" : "246, 246, 246"}, ${(0.92 * state.intensity).toFixed(3)})`;
    bg.style.background = `linear-gradient(155deg, ${stops.map((c) => css(c, strength)).join(", ")}), linear-gradient(${base}, ${base}), ${dark ? "#1b1a20" : "#d9d7e0"}`;
    mini.toggleAttribute("data-dark", dark);
    editor.toggleAttribute("data-dark", dark);
    for (const [name, value] of Object.entries(pageColors(state.handles, state.intensity, state.grain)))
      document.documentElement.style.setProperty(name, value);
    [...spaces.children].forEach((/** @type {HTMLElement} */ b, i) => {
      b.setAttribute("aria-checked", String(i === state.project));
      b.tabIndex = i === state.project ? 0 : -1;
    });
    grainLayer.style.opacity = String(state.grain * (dark ? 0.22 : 0.35));
  }

  function renderSwatches() {
    swatches.replaceChildren(
      ...PRESETS[state.page].map((hex) => {
        const b = document.createElement("button");
        b.type = "button";
        b.style.background = hex;
        b.setAttribute("aria-label", `Use ${hex}`);
        b.addEventListener("click", () => {
          const c = hsbOf(hex);
          state.handles[state.selected] = { h: c.s < 0.05 ? state.handles[state.selected].h : c.h, s: c.s, b: Math.max(0.12, c.b) };
          render();
        });
        return b;
      }),
    );
  }

  // Dragging -----------------------------------------------------------------------
  function dragOn(el, onMove, onStart) {
    el.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      el.setPointerCapture(e.pointerId);
      onStart?.(e);
      onMove(e);
      const move = (ev) => onMove(ev);
      const up = () => {
        el.removeEventListener("pointermove", move);
        el.removeEventListener("pointerup", up);
        el.removeEventListener("pointercancel", up);
      };
      el.addEventListener("pointermove", move);
      el.addEventListener("pointerup", up);
      el.addEventListener("pointercancel", up);
    });
  }

  let dragging = 0;
  // In the element's own pixels, so it holds while the editor is drawn scaled
  const local = (e, el) => {
    const r = el.getBoundingClientRect();
    const k = el.clientWidth / r.width;
    return { x: (e.clientX - r.left) * k, y: (e.clientY - r.top) * k };
  };
  dragOn(
    field,
    (e) => {
      const sz = size(),
        p = local(e, field),
        to = hsbAt(p.x, p.y, sz);
      if (dragging === 0) {
        // The big handle turns the whole set, so the colors stay in harmony.
        const first = state.handles[0],
          dh = to.h - first.h,
          ds = to.s - first.s;
        state.handles = state.handles.map((c, i) =>
          i === 0 ? { ...to, b: c.b } : { h: (c.h + dh + 1) % 1, s: Math.min(1, Math.max(0, c.s + ds)), b: c.b },
        );
      } else {
        state.handles[dragging] = { ...to, b: state.handles[dragging].b };
      }
      render();
    },
    (e) => {
      const sz = size(),
        p = local(e, field);
      let best = -1,
        bestDistance = 26;
      state.handles.forEach((c, i) => {
        const at = pointOf(c, sz),
          d = Math.hypot(at.x - p.x, at.y - p.y);
        if (d < bestDistance) {
          best = i;
          bestDistance = d;
        }
      });
      dragging = best >= 0 ? best : state.selected;
      state.selected = dragging;
    },
  );

  const setIntensity = (v) => {
    state.intensity = Math.min(1, Math.max(0, v));
    render();
  };
  dragOn(wave, (e) => setIntensity((local(e, wave).x - 8) / (wave.clientWidth - 16)));
  wave.addEventListener("keydown", (e) => {
    if (e.key === "ArrowRight" || e.key === "ArrowUp") {
      setIntensity(state.intensity + 0.05);
      e.preventDefault();
    }
    if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
      setIntensity(state.intensity - 0.05);
      e.preventDefault();
    }
  });

  const setGrain = (v) => {
    state.grain = Math.min(1, Math.max(0, v));
    render();
  };
  dragOn(dial, (e) => {
    const p = local(e, dial),
      r = dial.clientWidth / 2;
    let deg = (Math.atan2(p.x - r, -(p.y - r)) * 180) / Math.PI; // 0 at the top, clockwise
    deg = Math.max(-150, Math.min(150, deg));
    setGrain((deg + 150) / 300);
  });
  dial.addEventListener("keydown", (e) => {
    if (e.key === "ArrowRight" || e.key === "ArrowUp") {
      setGrain(state.grain + 0.05);
      e.preventDefault();
    }
    if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
      setGrain(state.grain - 0.05);
      e.preventDefault();
    }
  });

  // Buttons --------------------------------------------------------------------------
  addButton.addEventListener("click", () => {
    if (state.handles.length >= 3) return;
    const last = state.handles[state.handles.length - 1];
    state.handles.push({ h: (last.h + 0.18) % 1, s: Math.max(0.35, last.s), b: last.b });
    state.selected = state.handles.length - 1;
    render();
  });
  removeButton.addEventListener("click", () => {
    if (state.handles.length <= 1) return;
    state.handles.splice(state.selected === 0 ? state.handles.length - 1 : state.selected, 1);
    state.selected = Math.min(state.selected, state.handles.length - 1);
    render();
  });
  modeButtons.forEach((b) => {
    b.setAttribute("role", "radio");
    b.addEventListener("click", () => {
      state.mode = b.dataset.mode;
      render();
    });
  });
  document.getElementById("ed-prev").addEventListener("click", () => {
    state.page = (state.page + PRESETS.length - 1) % PRESETS.length;
    renderSwatches();
  });
  document.getElementById("ed-next").addEventListener("click", () => {
    state.page = (state.page + 1) % PRESETS.length;
    renderSwatches();
  });
  systemDark.addEventListener("change", render);
  // The page's own switch (night.js) takes the window along; the buttons here change only the window.
  const follow = () => {
    state.mode = document.documentElement.dataset.theme;
    render();
  };
  addEventListener("night", follow);
  addEventListener("resize", () => {
    drawDots();
    render();
  });

  // Projects --------------------------------------------------------------------------
  const labelsOf = document.getElementById("mini-labels"),
    lanesOf = document.getElementById("lanes");
  function open(i) {
    const old = PROJECTS[state.project],
      p = PROJECTS[i];
    if (state.handles.length) Object.assign(old, { handles: state.handles, intensity: state.intensity, grain: state.grain });
    Object.assign(state, { project: i, handles: p.handles.map((c) => ({ ...c })), intensity: p.intensity, grain: p.grain, selected: 0 });
    document.getElementById("mini-name").textContent = document.getElementById("mini-title").textContent = p.name;
    labelsOf.innerHTML = p.labels.map(([name, color]) => `<p class="mini-row"><i style="background:${color}"></i>${name}</p>`).join("");
    let id = 0;
    lanesOf.innerHTML = p.lanes
      .map(
        ([lane, ...cards]) =>
          `<div><p>${lane} <span>${cards.length}</span></p>${cards
            .map(
              ([title, label]) =>
                `<article><small>${p.key}-${++id}</small><b>${title}</b><span><i style="background:${p.labels[label][1]}"></i>${p.labels[label][0]}</span></article>`,
            )
            .join("")}</div>`,
      )
      .join("");
    render();
    window.BOARD = {
      key: p.key,
      name: p.name,
      labels: /** @type {[string, string][]} */ (p.labels),
      next: id + 1,
      projects: PROJECTS.map((x) => x.key),
      open,
    };
    dispatchEvent(new Event("board"));
  }
  spaces.append(
    ...PROJECTS.map((p, i) => {
      const b = document.createElement("button");
      b.type = "button";
      b.setAttribute("role", "radio");
      b.setAttribute("aria-label", p.name);
      b.title = p.name;
      b.style.setProperty("--dot", css(p.handles[0]));
      b.addEventListener("click", () => open(i));
      return b;
    }),
  );
  // One Tab stop per group; the arrow keys choose in it.
  for (const group of [spaces, /** @type {HTMLElement} */ (root.querySelector(".ed-modes"))])
    group.addEventListener("keydown", (e) => {
      const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
      if (!step) return;
      e.preventDefault();
      const all = /** @type {HTMLElement[]} */ ([...group.children]),
        to = all[(all.indexOf(/** @type {HTMLElement} */ (document.activeElement)) + step + all.length) % all.length];
      to.click();
      to.focus();
    });
  // The colors move by keyboard too: arrows turn and strengthen the selected one.
  field.addEventListener("keydown", (e) => {
    const [dh, ds] = { ArrowRight: [0.02, 0], ArrowLeft: [-0.02, 0], ArrowUp: [0, 0.05], ArrowDown: [0, -0.05] }[e.key] ?? [];
    if (dh === undefined) return;
    e.preventDefault();
    state.handles = state.handles.map((c, i) =>
      state.selected && i !== state.selected ? c : { h: (c.h + dh + 1) % 1, s: Math.min(1, Math.max(0, c.s + ds)), b: c.b },
    );
    render();
  });

  state.mode = document.documentElement.dataset.theme;
  drawDots();
  renderSwatches();
  open(0);
})();
