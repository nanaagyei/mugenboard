// Light and dark. The page starts light, whatever the system says, and remembers a choice in this
// browser. The switch is a card on a string: pulled, it draws a blind of night paper down over the
// page, torn along its edge, and pulled again the blind rolls up. Runs in <head>, before first paint.
(() => {
  const root = document.documentElement;
  const KEY = "mugen-night";
  const saved = () => {
    try {
      return localStorage.getItem(KEY);
    } catch {
      return null;
    }
  };
  const isNight = () => root.dataset.theme === "dark";
  /** Puts the page into one of the two; everything that has a look of its own hears of it. */
  function set(night) {
    root.dataset.theme = night ? "dark" : "light";
    /** @type {HTMLMetaElement} */ (document.querySelector("meta[name=color-scheme]")).content = night ? "dark" : "light";
    try {
      localStorage.setItem(KEY, night ? "1" : "");
    } catch {
      // Kept for this visit only.
    }
  }
  if (saved()) set(true);

  addEventListener("DOMContentLoaded", () => {
    const cord = document.getElementById("cord");
    const tag = /** @type {HTMLElement} */ (cord.querySelector(".tag"));
    const string = cord.querySelector(".string path");
    const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
    const picture = () => {
      cord.setAttribute("aria-checked", String(isNight()));
      /** @type {HTMLImageElement} */ (document.getElementById("linux-shot")).src = `shared/shots/mugen-${root.dataset.theme}.webp`;
      /** @type {any} */ (window).refreshClips?.();
    };
    picture();

    // The blind ------------------------------------------------------------------------
    const FRAMES = 48,
      TIME = 1050;
    const rough = (n) => {
      const v = Math.sin(n * 91.7 + 4.1) * 43758.5453;
      return v - Math.floor(v);
    };
    /** How far down the blind is at a time from 0 to 1: a tug, a breath, then it falls; up it snaps. */
    const depth = (t, height, up) => {
      if (up) {
        if (t < 0.16) return height + Math.sin((t / 0.16) * Math.PI) * 34;
        return height * (1 - ((t - 0.16) / 0.84) ** 1.9) - 70 * ((t - 0.16) / 0.84);
      }
      if (t < 0.22) return Math.sin((t / 0.22) * Math.PI * 0.72) * 95;
      const fall = (t - 0.22) / 0.78;
      return 73 + (height + 40) * fall ** 1.9;
    };
    /** The torn edge in every frame: the paper hangs lowest at the string and swings as it moves. */
    function frames(up) {
      const W = innerWidth,
        H = innerHeight;
      const from = cord.getBoundingClientRect().left + 22;
      const count = Math.round(clamp(W / 14, 30, 130));
      const sheet = [],
        fibre = [];
      for (let f = 0; f <= FRAMES; f++) {
        const t = f / FRAMES;
        const y = depth(t, H, up),
          speed = (depth(Math.min(1, t + 0.02), H, up) - y) / H / 0.02;
        const top = [],
          low = [];
        for (let i = 0; i <= count; i++) {
          const x = (i / count) * W;
          const near = Math.exp(-(((x - from) / 260) ** 2));
          const sag = up ? -near * 60 * Math.min(1, t * 3) : near * 90 * Math.min(1, t * 5) * (1 - t * 0.6);
          const swing = Math.sin(x / 130 + t * 17) * clamp(Math.abs(speed) * 14, 3, 24);
          const edge = Math.max(-20, y + sag + swing + rough(i) * 13);
          // At the end nothing of the edge may be left on the screen.
          const done = up ? edge * (1 - t ** 14) - 60 * t ** 14 : edge + (t === 1 ? 160 : 0);
          top.push(`${x.toFixed(1)}px ${done.toFixed(1)}px`);
          low.push(`${x.toFixed(1)}px ${(done + 5 + rough(i + 300) * 11).toFixed(1)}px`);
        }
        sheet.push(`polygon(0px -80px, ${W}px -80px, ${top.toReversed().join(", ")})`);
        fibre.push(`polygon(${top.join(", ")}, ${low.toReversed().join(", ")})`);
      }
      return { sheet, fibre };
    }
    let want = isNight();
    let running = null;
    /** Quick pulls count one by one: the one that is falling stops, and the last word wins. */
    async function toggle() {
      want = !want;
      if (running) return running.skipTransition();
      while (want !== isNight()) {
        const night = want;
        const change = () => {
          set(night);
          picture();
          dispatchEvent(new Event("night"));
        };
        if (still || !document.startViewTransition) return change();
        const { sheet, fibre } = frames(!night);
        const show = document.startViewTransition(() => {
          root.classList.add("pulling");
          root.classList.toggle("up", !night);
          change();
        });
        running = show;
        show.ready
          .then(() => {
            const how = { duration: night ? TIME : TIME * 0.85, easing: "linear", fill: /** @type {FillMode} */ ("both") };
            root.animate({ clipPath: sheet }, { ...how, pseudoElement: `::view-transition-${night ? "new" : "old"}(root)` });
            root.animate({ clipPath: fibre }, { ...how, pseudoElement: "::view-transition-new(blind)" });
          })
          // Skipped: the page has already changed.
          .catch(() => {});
        await show.finished;
        running = null;
        root.classList.remove("pulling", "up");
      }
    }

    // The string: a weight on a spring, pulled by hand, by a click, or swung by the scroll ----
    const REST = 24;
    const at = { x: 0, y: 0, vx: 0, vy: 0 };
    let held = null,
      frame = 0,
      last = scrollY;
    const draw = () => {
      tag.style.transform = `translate(${at.x}px, ${at.y}px) rotate(${-at.x * 1.1}deg)`;
      const slack = Math.max(0, -at.y);
      string.setAttribute("d", `M30 0Q${30 + at.x * 0.3 + slack} ${(REST + at.y) / 2} ${30 + at.x} ${REST + at.y + 1}`);
    };
    const step = () => {
      frame = 0;
      if (!held) {
        at.vx = (at.vx - at.x * 0.05) * 0.94;
        at.vy = (at.vy - at.y * 0.16) * 0.8;
        at.x += at.vx;
        at.y += at.vy;
      }
      draw();
      if (Math.abs(at.vx) + Math.abs(at.vy) + Math.abs(at.x) + Math.abs(at.y) > 0.08) wake();
    };
    const wake = () => {
      if (!frame && !still) frame = requestAnimationFrame(step);
    };
    addEventListener(
      "scroll",
      () => {
        at.vx += clamp((scrollY - last) * 0.012, -1.2, 1.2);
        last = scrollY;
        wake();
      },
      { passive: true },
    );
    let pulled = false;
    cord.addEventListener("pointerdown", (e) => {
      if (e.button) return;
      cord.setPointerCapture(e.pointerId);
      held = { x: e.clientX, y: e.clientY };
      pulled = false;
    });
    cord.addEventListener("pointermove", (e) => {
      if (!held) return;
      const dx = e.clientX - held.x,
        dy = e.clientY - held.y;
      if (Math.hypot(dx, dy) > 4) pulled = true;
      // It gives less the further it is pulled.
      at.y = dy > 0 ? 80 * (1 - Math.exp(-dy / 80)) : dy * 0.2;
      at.x = clamp(dx * 0.5, -26, 26);
      wake();
    });
    const release = (e) => {
      if (!held) return;
      held = null;
      const far = at.y > 20;
      at.vx = at.vy = 0;
      wake();
      if (pulled && far && e.type === "pointerup") toggle();
    };
    cord.addEventListener("pointerup", release);
    cord.addEventListener("pointercancel", release);
    cord.addEventListener("click", () => {
      // A pull ends in a click too, and has had its say.
      if (pulled) {
        pulled = false;
        return;
      }
      at.vy = 9;
      wake();
      toggle();
    });
    draw();
  });
})();
