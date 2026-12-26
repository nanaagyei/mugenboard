const facts = window.FACTS;
const still = matchMedia("(prefers-reduced-motion: reduce)");
const $ = (id) => document.getElementById(id);

// ---- Downloads -------------------------------------------------------------------------------

const released = Boolean(facts.version);
const linkFor = (os) => released
  ? `${facts.repo}/releases/latest/download/${facts.files[os]}`
  : `${facts.repo}#${facts.build[os] ?? facts.build.windows}`;
for (const a of document.querySelectorAll("[data-os]")) {
  a.href = linkFor(a.dataset.os);
  if (!released && a.classList.contains("get")) a.querySelector("b").textContent = a.querySelector("b").textContent.replace("Download", "Build it");
}
// Install steps make no sense before there is something to install.
if (!released) for (const steps of document.querySelectorAll(".rows p")) steps.textContent = "Build it from the source, step by step.";

const note = $("note");
const next = {
  mac: "Mugen is downloading. The first time you open it, choose Open Anyway in System Settings › Privacy & Security.",
  windows: "Mugen is downloading. Unzip it and run Mugen.exe.",
  linux: "Mugen is downloading. Unpack it and run ./install.sh.",
};
note.textContent = released ? `Version ${facts.version}, free and open source.` : "The first release is on its way. Until then, you can build it yourself.";

// The visitor's own system leads.
const agent = navigator.userAgent;
const phone = /Android|iPhone|iPad|Mobile/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1);
const own = phone ? null : /Windows/.test(agent) ? "windows" : /Mac/.test(agent) ? "mac" : /Linux/.test(agent) ? "linux" : null;
const todo = $("todo").querySelector(".slots");
const done = $("done").querySelector(".slots");
if (own) {
  const card = todo.querySelector(`[data-os="${own}"]`);
  card.classList.add("own");
  todo.prepend(card);
}

/** Runs `change`, then glides every download card from where it was to where it is now. */
function glide(change) {
  const cards = [...document.querySelectorAll(".get")];
  const before = new Map(cards.map((card) => [card, card.getBoundingClientRect()]));
  change();
  if (still.matches) return;
  for (const card of cards) {
    const a = before.get(card), b = card.getBoundingClientRect();
    const x = a.left - b.left, y = a.top - b.top;
    if (Math.hypot(x, y) < 1) continue;
    card.style.zIndex = 4;
    card.animate([{ transform: `translate(${x}px, ${y}px)` }, {}], { duration: 460, easing: "cubic-bezier(.32,.72,0,1)" })
      .finished.finally(() => { card.style.zIndex = ""; });
  }
}
function finish(card) {
  note.textContent = next[card.dataset.os];
  if (card.parentElement === done) return;
  const focused = document.activeElement === card;
  glide(() => { card.style.transform = ""; done.append(card); });
  if (focused) card.focus({ preventScroll: true });
}

for (const card of document.querySelectorAll(".get")) {
  let from = null, moved = false;
  card.draggable = false;
  card.addEventListener("pointerdown", (e) => {
    if (e.button || e.pointerType === "touch") return;
    from = { x: e.clientX, y: e.clientY };
    moved = false;
  });
  card.addEventListener("pointermove", (e) => {
    if (!from) return;
    const x = e.clientX - from.x, y = e.clientY - from.y;
    if (!moved && Math.hypot(x, y) < 6) return;
    if (!moved) { moved = true; card.setPointerCapture(e.pointerId); card.classList.add("lifted"); }
    card.style.transform = `translate(${x}px, ${y}px) rotate(${Math.max(-4, Math.min(4, x / 40))}deg)`;
    $("done").classList.toggle("over", overDone(e));
  });
  const drop = (e) => {
    if (!from) return;
    from = null;
    if (!moved) return;
    const landed = e.type === "pointerup" && overDone(e);
    $("done").classList.remove("over");
    card.classList.remove("lifted");
    if (landed) { finishDrag = card; card.click(); }
    else glide(() => { card.style.transform = ""; });
  };
  card.addEventListener("pointerup", drop);
  card.addEventListener("pointercancel", drop);
  card.addEventListener("click", (e) => {
    if (finishDrag === card) finishDrag = null;
    else if (moved) { moved = false; e.preventDefault(); return; }
    // A new tab or window leaves the card where it is.
    if (released && !(e.metaKey || e.ctrlKey || e.shiftKey || e.button)) finish(card);
    else card.style.transform = "";
  });
}
let finishDrag = null;
function overDone(e) {
  const box = $("done").getBoundingClientRect();
  return e.clientX > box.left && e.clientX < box.right && e.clientY > box.top && e.clientY < box.bottom;
}

// ---- The endless board -----------------------------------------------------------------------

// Lanes and the cards in them wrap around, so the board has no end in any direction.
const lanes = [
  [["Give each project its own colors", "Themes", "#b08cf0"], ["Swipe to the next project", "Projects", "#4aa3e0"], ["Pin what matters this week", "Projects", "#4aa3e0"], ["Rename a card in place", "Board", "#e0563f"], ["Put a due date on it", "Planning", "#2f9e6e"]],
  [["Search every project at once", "Search", "#e08a1f"], ["Move a card without the mouse", "Keyboard", "#4a5be0"], ["Hide the sidebar", "Keyboard", "#4a5be0"], ["Jump Home to see what's due", "Planning", "#2f9e6e"]],
  [["Let an agent take the next task", "Agents", "#c2459b"], ["See which agent holds a card", "Agents", "#c2459b"], ["Read what changed, and when", "History", "#e0563f"], ["Set a value back from History", "History", "#e0563f"], ["Attach a file", "Notes", "#e08a1f"]],
  [["Write notes in Markdown", "Notes", "#e08a1f"], ["Paste in some code", "Notes", "#e08a1f"], ["Link the commit that fixed it", "Git", "#2f9e6e"], ["Tick off a checklist", "Notes", "#e08a1f"]],
  [["Work on a train with no signal", "Offline", "#4aa3e0"], ["Back up every day", "Your data", "#4a5be0"], ["Export it all as one file", "Your data", "#4a5be0"], ["Archive it; the history stays", "Your data", "#4a5be0"], ["Pick one of ten icons", "Themes", "#b08cf0"]],
  [["Mark what's blocking what", "Planning", "#2f9e6e"], ["Give agents a short handoff", "Agents", "#c2459b"], ["Add a lane for reviews", "Board", "#e0563f"], ["Bring in issues from a CSV", "Your data", "#4a5be0"]],
];
const plane = $("plane");
const pitch = 280;
let id = 0;
const texts = lanes.map((cards) => cards.map(([title, tag, dot]) =>
  `<div class="card"><small>MUG-${++id}</small><b>${title}</b><br><span class="tag" style="--dot:${dot}">${tag}</span></div>`).join(""));
let columns = [], x = -60, y = -40, vx = -9, vy = -5, held = null, seen = true, last = 0;
const mod = (a, n) => ((a % n) + n) % n;

function layBoard() {
  const count = Math.ceil(plane.clientWidth / pitch) + 1;
  const total = Math.max(count, lanes.length);
  const tall = plane.clientHeight;
  plane.innerHTML = "";
  columns = Array.from({ length: total }, (_, i) => {
    const lane = document.createElement("div");
    const roll = document.createElement("div");
    lane.className = "plane-lane";
    roll.className = "plane-roll";
    roll.innerHTML = texts[i % texts.length];
    lane.append(roll);
    plane.append(lane);
    const once = roll.offsetHeight;
    // Enough copies to fill the lane while one of them is on its way out.
    roll.innerHTML = texts[i % texts.length].repeat(Math.ceil(tall / once) + 1);
    return { lane, roll, once, shift: (i * 97) % 211 };
  });
  drawBoard();
}
function drawBoard() {
  const wide = columns.length * pitch;
  columns.forEach(({ lane, roll, once, shift }, i) => {
    lane.style.transform = `translateX(${mod(i * pitch + x, wide) - pitch}px)`;
    roll.style.transform = `translateY(${mod(y + shift, once) - once}px)`;
  });
}
function tick(now) {
  const dt = Math.min(0.05, (now - last) / 1000 || 0);
  last = now;
  if (!seen || document.hidden) return;
  if (!held) {
    x += vx * dt;
    y += vy * dt;
    // A throw slows down to the board's own slow drift.
    const ease = Math.exp(-2.6 * dt);
    vx = -9 + (vx + 9) * ease;
    vy = -5 + (vy + 5) * ease;
    drawBoard();
  }
  if (!still.matches) requestAnimationFrame(tick);
}
const run = () => { last = performance.now(); if (!still.matches) requestAnimationFrame(tick); };

plane.addEventListener("pointerdown", (e) => {
  if (e.button) return;
  held = { x: e.clientX, y: e.clientY, at: performance.now() };
  vx = vy = 0;
  plane.setPointerCapture(e.pointerId);
  plane.classList.add("held");
});
plane.addEventListener("pointermove", (e) => {
  if (!held) return;
  const now = performance.now(), dt = Math.max(1, now - held.at) / 1000;
  const dx = e.clientX - held.x, dy = e.clientY - held.y;
  x += dx;
  y += dy;
  vx = vx * 0.6 + (dx / dt) * 0.4;
  vy = vy * 0.6 + (dy / dt) * 0.4;
  held = { x: e.clientX, y: e.clientY, at: now };
  drawBoard();
});
const letGo = () => {
  if (held && performance.now() - held.at > 90) vx = vy = 0;
  held = null;
  plane.classList.remove("held");
};
plane.addEventListener("pointerup", letGo);
plane.addEventListener("pointercancel", letGo);

new IntersectionObserver(([entry]) => {
  const was = seen;
  seen = entry.isIntersecting;
  $("bar").classList.toggle("on", !seen);
  if (seen && !was) run();
}).observe($("top"));
document.addEventListener("visibilitychange", () => { if (!document.hidden && seen) run(); });
still.addEventListener("change", run);
let size = "";
new ResizeObserver(() => {
  const now = `${plane.clientWidth}x${plane.clientHeight}`;
  if (now !== size) { size = now; layBoard(); }
}).observe(plane);
document.fonts?.ready.then(layBoard);
layBoard();
run();

// ---- A card opens into the app ---------------------------------------------------------------

const open = $("open");
const clamp = (n) => Math.max(0, Math.min(1, n));
let waiting = false;
function openCard() {
  waiting = false;
  if (still.matches) { open.style.removeProperty("--p"); open.style.removeProperty("--say"); return; }
  const box = open.getBoundingClientRect();
  // Starts as the card comes into view and is fully open a good while before the scene lets go.
  const t = clamp((innerHeight * 0.75 - box.top) / (innerHeight * 1.25));
  const p = t * t * (3 - 2 * t);
  open.style.setProperty("--p", p.toFixed(4));
  open.style.setProperty("--say", clamp((p - 0.7) / 0.25).toFixed(3));
}
const scrolled = () => { if (!waiting) { waiting = true; requestAnimationFrame(openCard); } };
addEventListener("scroll", scrolled, { passive: true });
addEventListener("resize", scrolled);
still.addEventListener("change", scrolled);
openCard();

// ---- The strip of lanes: drag it with a mouse, as on the board ---------------------------------

const strip = $("strip");
let grip = null;
strip.addEventListener("pointerdown", (e) => {
  if (e.button || e.pointerType !== "mouse" || e.offsetY > strip.clientHeight) return;
  grip = { x: e.clientX, left: strip.scrollLeft };
});
addEventListener("pointermove", (e) => {
  if (!grip) return;
  if (Math.abs(e.clientX - grip.x) > 4) strip.classList.add("held");
  strip.scrollLeft = grip.left - (e.clientX - grip.x);
});
const release = () => { grip = null; strip.classList.remove("held"); };
addEventListener("pointerup", release);
addEventListener("pointercancel", release);
