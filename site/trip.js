// The card's trip: the visitor's line becomes a card on the small board, and that card goes down the
// page with them, from one .place to the next, until it drops into the mark beside the downloads.
//
// Every .place holds the card as it looks there, so the page reads the same without any of this: on
// small windows, with reduced motion, or without JavaScript. On a wide window GSAP carries one copy
// (#traveler) between them while the visitor scrolls. At rest the card in the place is the real one.
(() => {
  /** @type {<T extends HTMLElement = HTMLElement>(id: string) => T} */
  const by = (id) => /** @type {any} */ (document.getElementById(id));
  const all = (selector, from = document) => /** @type {HTMLElement[]} */ ([...from.querySelectorAll(selector)]);
  const root = document.documentElement;
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const lanes = by("lanes");
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
  const mix = (a, b, t) => a + (b - a) * t;

  // The card ------------------------------------------------------------------------
  const FIRST = "Fix the sign-up page !high friday *Events";
  const LANES = ["Backlog", "To Do", "In Progress", "Done"];
  const DAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
  const PRIORITIES = ["low", "medium", "high", "urgent"];
  // What stands before and after the card in each project.
  const CHAINS = {
    GDN: ["Renew the water permit", "Build two raised beds", "Plan the open day"],
    TOUR: ["Book the van", "Confirm the Lisbon date", "Print fifty shirts"],
    THS: ["Read the two new papers", "Redraw figure three", "Write chapter four"],
  };
  const card = { title: "", priority: "", day: "", labels: [], lane: 1, own: false, accepted: false };
  const capital = (word) => word[0].toUpperCase() + word.slice(1);
  const id = () => `${window.BOARD.key}-${window.BOARD.next}`;

  /** Reads a line as Quick Add does: what it doesn't know stays in the title. */
  function read(line) {
    const found = { title: "", priority: "", day: "", labels: [], project: -1 };
    const words = [];
    for (const word of line.trim().split(/\s+/)) {
      const rest = word.slice(1).toLowerCase();
      const label = window.BOARD.labels.find(([name]) => name.toLowerCase() === rest);
      const day = ["today", "tomorrow"].includes(word.toLowerCase())
        ? word.toLowerCase()
        : word.length > 2 && DAYS.find((d) => d === word.toLowerCase() || d.slice(0, 3) === word.toLowerCase());
      if (word[0] === "!" && PRIORITIES.includes(rest) && !found.priority) found.priority = capital(rest);
      else if (word[0] === "*" && label) found.labels.push(label);
      else if (word[0] === "#" && window.BOARD.projects.includes(rest.toUpperCase()))
        found.project = window.BOARD.projects.indexOf(rest.toUpperCase());
      else if (day && !found.day) found.day = capital(day);
      else words.push(word);
    }
    found.title = words.join(" ");
    return found;
  }
  function chips(into, { priority, day, labels }) {
    into.replaceChildren(
      ...[[priority], [day], ...labels]
        .filter(([text]) => text)
        .map(([text, color]) => {
          const chip = document.createElement("i");
          chip.textContent = text;
          if (color) chip.style.setProperty("--dot", color);
          return chip;
        }),
    );
  }

  // History: what really happened to the card on this page ----------------------------
  const past = [];
  const clock = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
  /** Notes a change; one of the same kind as the last takes its place, as an edit within a minute does. */
  function note(kind, text) {
    if (past[0]?.kind === kind) past.shift();
    past.unshift({ kind, text, at: clock.format(new Date()) });
    by("log").replaceChildren(
      ...past.slice(0, 8).map((entry) => {
        const li = document.createElement("li"),
          time = document.createElement("time"),
          what = document.createElement("span");
        time.textContent = entry.at;
        what.textContent = entry.text;
        li.append(time, what);
        return li;
      }),
    );
    dress();
  }

  // Drawing ---------------------------------------------------------------------------
  const term = by("term");
  let story = "";
  const setNote = (at, text, good = false) => {
    const el = /** @type {HTMLElement} */ (document.querySelector(`[data-note="${at}"]`));
    el.textContent = text;
    el.classList.toggle("good", good);
    dress();
  };
  function draw() {
    for (const el of all("[data-card=id]")) el.textContent = id();
    for (const el of all("[data-card=title]")) el.textContent = card.title;
    for (const el of all("[data-card=chips]")) chips(el, card);
    const branch = card.title
      .toLowerCase()
      .replace(/[^\p{L}\p{N}]+/gu, "-")
      .replace(/^-|-$/g, "")
      .slice(0, 28);
    story = `$ mugen agents start ${id()}\nBranch ${window.BOARD.next}-${branch}, in its own folder.\n\nRead ${id()} and its comments.\nClaimed it.\nChanged 2 files.\nRan the checks: passed.\nLeft it for you to review.`;
    by("diff").classList.toggle("drawn", card.own);
    const [first, second, after] = CHAINS[window.BOARD.key];
    by("n1").textContent = first;
    by("n2").textContent = second;
    by("n3").textContent = after;
    write();
  }

  // The small board --------------------------------------------------------------------
  const home = document.createElement("div");
  home.className = "place";
  home.dataset.stop = "board";
  home.innerHTML = `<article class="card" tabindex="0" role="button"><small data-card="id"></small><b data-card="title"></b><span class="chips" data-card="chips"></span></article>`;
  const held = /** @type {HTMLElement} */ (home.firstElementChild);
  const laneEls = () => /** @type {HTMLElement[]} */ ([...lanes.children]);
  /** Puts the card into a lane, before the item at `y`, and lets the others make room. */
  function settle(lane, y = 0) {
    const others = all("#lanes article").filter((el) => el !== held);
    const before = new Map([...others, held].map((el) => [el, el.getBoundingClientRect()]));
    const into = laneEls()[lane];
    const next = [...into.querySelectorAll(":scope > article")].find((el) => {
      const r = el.getBoundingClientRect();
      return r.top + r.height / 2 > y;
    });
    into.insertBefore(home, next ?? null);
    for (const el of laneEls()) el.querySelector("p span").textContent = String(el.querySelectorAll("article").length);
    held.setAttribute("aria-label", `${card.title}, in ${LANES[lane]}. The left and right arrow keys move it.`);
    if (card.lane !== lane) note("lane", `You moved it to ${LANES[lane]}`);
    card.lane = lane;
    if (still) return;
    for (const el of others) {
      const a = before.get(el),
        b = el.getBoundingClientRect();
      if (a.top !== b.top && a.left === b.left)
        gsap.fromTo(el, { y: a.top - b.top }, { y: 0, duration: 0.35, ease: "power3.out", clearProps: "transform" });
    }
    return before.get(held);
  }

  // It can be picked up and thrown: it lands in the lane it was heading for.
  held.addEventListener("pointerdown", (e) => {
    if (!moving() || e.button) return;
    e.preventDefault();
    held.focus({ preventScroll: true });
    held.setPointerCapture(e.pointerId);
    gsap.killTweensOf(held);
    const from = { x: e.clientX, y: e.clientY };
    const base = { x: Number(gsap.getProperty(held, "x")), y: Number(gsap.getProperty(held, "y")) };
    let last = { x: e.clientX, y: e.clientY, at: e.timeStamp },
      speed = { x: 0, y: 0 };
    home.classList.add("held");
    gsap.to(held, { scale: 1.05, duration: 0.15 });
    const lean = gsap.quickTo(held, "rotation", { duration: 0.3 });
    const target = (x) => {
      const at = laneEls().map((el) => el.getBoundingClientRect());
      const found = at.findIndex((r) => x < r.right + 5);
      return found < 0 ? at.length - 1 : found;
    };
    const mark = (lane) => {
      laneEls().forEach((el, i) => {
        el.classList.toggle("over", i === lane);
      });
    };
    const move = (ev) => {
      const time = Math.max(1, ev.timeStamp - last.at);
      speed = { x: mix(speed.x, (ev.clientX - last.x) / time, 0.5), y: mix(speed.y, (ev.clientY - last.y) / time, 0.5) };
      last = { x: ev.clientX, y: ev.clientY, at: ev.timeStamp };
      gsap.set(held, { x: base.x + ev.clientX - from.x, y: base.y + ev.clientY - from.y });
      lean(clamp(speed.x * 9, -14, 14));
      mark(target(ev.clientX));
    };
    const up = (ev) => {
      held.removeEventListener("pointermove", move);
      held.removeEventListener("pointerup", up);
      held.removeEventListener("pointercancel", up);
      mark(-1);
      const fresh = ev.type === "pointerup" && ev.timeStamp - last.at < 80;
      const goal = { x: last.x + (fresh ? speed.x * 170 : 0), y: last.y + (fresh ? speed.y * 170 : 0) };
      gsap.killTweensOf(held);
      gsap.set(held, { rotation: 0, scale: 1 });
      const was = settle(ev.type === "pointerup" ? target(goal.x) : card.lane, goal.y);
      gsap.set(held, { x: 0, y: 0 });
      const now = held.getBoundingClientRect();
      gsap.fromTo(
        held,
        { x: was.left - now.left, y: was.top - now.top, rotation: clamp(speed.x * 9, -14, 14), scale: 1.05 },
        {
          x: 0,
          y: 0,
          rotation: 0,
          scale: 1,
          duration: 0.75,
          ease: "elastic.out(0.7, 0.75)",
          onComplete: () => home.classList.remove("held"),
        },
      );
    };
    held.addEventListener("pointermove", move);
    held.addEventListener("pointerup", up);
    held.addEventListener("pointercancel", up);
  });
  held.addEventListener("keydown", (e) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    settle(clamp(card.lane + step, 0, 3));
    held.focus({ preventScroll: true });
    held.scrollIntoView({ block: "nearest", inline: "nearest" });
  });
  // Without the drag, a tap moves it one lane on.
  held.addEventListener("click", () => {
    if (moving()) return;
    settle((card.lane + 1) % 4);
    held.scrollIntoView({ block: "nearest", inline: "center", behavior: "smooth" });
  });

  // The traveler ------------------------------------------------------------------------
  const traveler = by("traveler");
  const carried = /** @type {HTMLElement} */ (traveler.firstElementChild);
  const front = /** @type {HTMLElement} */ (carried.children[0]);
  const back = /** @type {HTMLElement} */ (carried.children[1]);
  const blank = /** @type {HTMLElement} */ (carried.children[2]);
  const places = [home, ...all("main .place")];
  /** The stops in order: the places, then the mark in the menu, then the large mark. */
  const stops = [...places, by("logo-card"), by("giant-card")];
  const MARK = places.length;
  const PAST = MARK - 1;
  let legs = [],
    at = 0,
    flying = false,
    // While the page writes the first line, the card isn't there yet.
    unborn = false,
    worn = "";
  const moving = () => legs.length > 0;

  /** Gives the traveler the looks of the card at a stop. */
  function dress(stop = worn === "" ? 0 : Number(worn)) {
    worn = String(stop);
    const face = /** @type {HTMLElement} */ (places[Math.min(stop, PAST - 1)].firstElementChild.cloneNode(true));
    for (const el of [face, .../** @type {Element} */ (face).querySelectorAll("*")]) {
      const plain = /** @type {HTMLElement} */ (el);
      for (const name of ["id", "tabindex", "role", "style"]) if (name !== "style" || !plain.closest(".chips")) plain.removeAttribute(name);
    }
    // On a dark board it leaves as a dark card.
    face.classList.toggle("night", stop === 0 && by("mini").hasAttribute("data-dark"));
    front.replaceChildren(face);
    const other = /** @type {HTMLElement} */ (places[PAST].firstElementChild.cloneNode(true));
    for (const el of all("[id]", /** @type {any} */ (other))) el.removeAttribute("id");
    back.replaceChildren(other);
  }
  const roundness = (i, r) => (i >= MARK ? r.width * 0.31 : 14);
  /** Draws the traveler part of the way between two stops. */
  function carry(a, b, t, x = gsap.parseEase("sine.inOut")(t)) {
    const from = stops[a].getBoundingClientRect(),
      to = stops[b].getBoundingClientRect();
    const w = mix(from.width, to.width, x),
      h = mix(from.height, to.height, x),
      round = mix(roundness(a, from), roundness(b, to), x);
    Object.assign(traveler.style, {
      width: `${w}px`,
      height: `${h}px`,
      fontSize: `${a >= MARK ? 0 : mix(a ? 17 : 13, b === MARK ? 0 : 17, x)}px`,
      transform: `translate(${mix(from.left, to.left, x)}px, ${mix(from.top, to.top, t)}px)`,
    });
    const half = t < 0.5 ? a : b;
    if (worn !== String(Math.min(half, PAST))) dress(Math.min(half, PAST));
    const turn = b === PAST ? clamp((t - 0.35) / 0.55, 0, 1) * 180 : a === PAST ? 180 : 0;
    carried.style.setProperty("--turn", String(turn));
    gsap.set(carried, { rotationY: turn, y: -Math.sin(t * Math.PI) * 14 });
    for (const el of [carried, blank, front.firstElementChild, back.firstElementChild]) {
      const side = /** @type {HTMLElement} */ (el);
      side.style.borderRadius = `${round}px`;
    }
    blank.style.opacity = String(b < MARK ? 0 : a >= MARK ? 1 : clamp(t * 2.4 - 0.9, 0, 1));
    // In front of whichever side faces the visitor.
    blank.style.transform = `translateZ(${turn > 90 ? -2 : 2}px)`;
    blank.style.setProperty("--blank", a >= MARK ? `color-mix(in srgb, var(--main) ${Math.round(t * 100)}%, #fff)` : "#fff");
  }
  function show(where) {
    // `where` is the stop the card rests at, or -1 on the way.
    traveler.classList.toggle("on", where < 0);
    places.forEach((el, i) => {
      el.classList.toggle("empty", i !== where);
    });
    root.classList.toggle("parked", where === MARK);
    if (where === MARK + 1 && !root.classList.contains("landed"))
      gsap.fromTo("#giant", { scaleY: 0.94, transformOrigin: "50% 100%" }, { scaleY: 1, duration: 0.8, ease: "elastic.out(1, 0.4)" });
    root.classList.toggle("landed", where === MARK + 1);
  }
  let sway = (_) => {};
  function place() {
    if (!moving() || flying || unborn) return;
    let leg = legs.findLastIndex((l) => l.progress > 0);
    const t = leg < 0 ? 0 : legs[leg].progress;
    leg = Math.max(0, leg);
    const resting = t <= 0 ? leg : t >= 1 ? leg + 1 : -1;
    if (resting < 0) {
      carry(leg, leg + 1, t);
      sway(clamp(legs[leg].getVelocity() / 260, -7, 7) * (leg % 2 ? 1 : -1));
    }
    if (resting !== at) {
      at = resting;
      show(at);
    }
  }

  // The scenes ----------------------------------------------------------------------------
  // What blocks it: the second waits for the first.
  const blockers = [by("n1"), by("n2")];
  const wires = ["w1", "w2", "w3"].map((w) => document.getElementById(w));
  const refuse = (el) =>
    !still && gsap.fromTo(el, { x: -7 }, { x: 0, duration: 0.5, ease: "elastic.out(1.4, 0.25)", clearProps: "transform" });
  const isDone = (el) => el.getAttribute("aria-pressed") === "true";
  blockers.forEach((el, i) => {
    el.addEventListener("click", () => {
      if (i === 1 && !isDone(blockers[0])) return refuse(blockers[0]);
      if (i === 0 && isDone(blockers[1])) return refuse(blockers[1]);
      el.setAttribute("aria-pressed", String(!isDone(el)));
      const left = blockers.filter((b) => !isDone(b)).length;
      setNote("chain", left ? `Blocked by ${left}` : "Nothing in its way", !left);
      note("blocked", left === 0 ? "You cleared what was in its way" : left === 1 ? "One item still blocks it" : "Two items block it");
    });
  });

  // Comments: the visitor's own goes below the others.
  by("comment").addEventListener("submit", (e) => {
    e.preventDefault();
    const field = /** @type {HTMLInputElement} */ (by("comment-text"));
    const text = field.value.trim();
    if (!text) return;
    const li = document.createElement("li"),
      face = document.createElement("i"),
      p = document.createElement("p"),
      name = document.createElement("b");
    face.textContent = "Y";
    name.textContent = "You";
    p.append(
      name,
      ...text.split(/(@(?:Ama|Jonas)\b)/i).map((part) => {
        if (!/^@(ama|jonas)$/i.test(part)) return part;
        const mark = document.createElement("mark");
        mark.textContent = part;
        return mark;
      }),
    );
    li.append(face, p);
    const mine = all("#comments .mine");
    if (mine.length > 1) mine[0].remove();
    li.className = "mine";
    by("comments").append(li);
    field.value = "";
    note("comment", `You commented: “${text}”`);
    if (!still) gsap.from(li, { y: 18, scale: 0.94, autoAlpha: 0, transformOrigin: "0 100%", duration: 0.35, ease: "back.out(1.8)" });
    if (moving()) ScrollTrigger.refresh();
  });

  // The agent: the terminal writes as the visitor scrolls, then hands in its work.
  const review = by("review");
  const accept = /** @type {HTMLButtonElement} */ (by("accept"));
  const ask = /** @type {HTMLButtonElement} */ (by("ask"));
  let written = 1,
    redo = false;
  function write() {
    term.textContent = redo ? `${story}\n\nRead your comment. Trying again.` : story.slice(0, Math.ceil(story.length * written));
    review.classList.toggle("up", written >= 1 && !redo);
    if (card.accepted) setNote("agent", "Accepted, and in Done", true);
    else if (redo || (written > 0.3 && written < 1)) setNote("agent", "claude is working");
    else setNote("agent", written >= 1 ? "Waiting for your review" : "Ready for an agent");
  }
  accept.addEventListener("click", () => {
    card.accepted = true;
    accept.disabled = ask.disabled = true;
    accept.textContent = "Accepted";
    note("review", "You accepted what claude did, and it moved to Done");
    write();
    if (!still)
      gsap.fromTo(
        '[data-stop="agent"] .card',
        { scale: 1.06, rotation: -2 },
        { scale: 1, rotation: 0, duration: 0.7, ease: "elastic.out(1, 0.45)", clearProps: "transform" },
      );
  });
  ask.addEventListener("click", () => {
    ask.disabled = true;
    note("review", "You asked claude for changes");
    redo = true;
    write();
    setTimeout(
      () => {
        redo = false;
        by("fix").textContent = '<input name="phone" type="tel" autocomplete="tel" required>';
        note("agent", "claude changed one more line");
        write();
      },
      still ? 0 : 1900,
    );
  });

  // Colors are part of its past too.
  let colors = "",
    waiting = 0;
  by("editor").addEventListener("pointerup", () => {
    clearTimeout(waiting);
    waiting = setTimeout(() => {
      const now = root.style.getPropertyValue("--deep");
      if (now !== colors) note("colors", `You gave ${window.BOARD.name} new colors`);
      colors = now;
    }, 500);
  });

  addEventListener("night", () =>
    note("night", document.documentElement.dataset.theme === "dark" ? "You pulled the blind down" : "You let the light back in"),
  );

  // The first line --------------------------------------------------------------------------
  const quick = by("quick");
  const line = /** @type {HTMLInputElement} */ (by("quick-line"));
  /** Makes the card out of a line, and lets it jump from there onto the board. */
  function add(text, own) {
    const found = read(text);
    if (!found.title) return false;
    if (found.project >= 0 && window.BOARD.projects[found.project] !== window.BOARD.key) {
      window.BOARD.open(found.project);
      Object.assign(found, read(text));
    }
    Object.assign(card, { title: found.title, priority: found.priority, day: found.day, labels: found.labels, own });
    settle(1);
    past.length = 0;
    draw();
    note("made", own ? `You wrote “${card.title}”` : `Created in ${window.BOARD.name}`);
    if (moving()) {
      unborn = true;
      ScrollTrigger.refresh();
      jump();
    }
    return true;
  }
  function jump() {
    unborn = false;
    if (scrollY > 200) {
      at = NaN;
      return place();
    }
    const start = quick.getBoundingClientRect(),
      end = home.getBoundingClientRect();
    flying = true;
    show(-1);
    dress(0);
    Object.assign(traveler.style, { width: `${end.width}px`, height: `${end.height}px`, fontSize: "13px" });
    blank.style.opacity = "0";
    gsap.set(carried, { rotationY: 0, y: 0 });
    const spot = { x: start.left + 20, y: start.top, turn: -6 };
    const put = () => {
      // Read again each time: the visitor may be scrolling.
      const now = home.getBoundingClientRect();
      traveler.style.transform = `translate(${spot.x + now.left - end.left}px, ${spot.y + now.top - end.top}px)`;
      gsap.set(carried, { rotation: spot.turn });
    };
    gsap
      .timeline({
        onUpdate: put,
        onComplete: () => {
          flying = false;
          gsap.set(carried, { rotation: 0 });
          at = NaN;
          place();
          gsap.fromTo(
            held,
            { rotation: 3.5, transformOrigin: "50% 0%" },
            { rotation: 0, duration: 1.1, ease: "elastic.out(1.2, 0.3)", clearProps: "transform,transformOrigin" },
          );
        },
      })
      .to(spot, { x: end.left, duration: 0.62, ease: "power2.inOut" }, 0)
      .to(spot, { y: start.top - 34, duration: 0.2, ease: "power2.out" }, 0)
      .to(spot, { y: end.top, duration: 0.42, ease: "power2.in" }, 0.2)
      .to(spot, { turn: 4, duration: 0.62, ease: "sine.inOut" }, 0);
    put();
  }
  line.addEventListener("input", () => chips(by("quick-chips"), read(line.value)));
  quick.addEventListener("submit", (e) => {
    e.preventDefault();
    stopTyping();
    if (!line.value.trim()) line.value = line.placeholder;
    if (!add(line.value, line.value !== line.placeholder)) return refuse(quick);
    line.value = "";
    chips(by("quick-chips"), read(""));
  });
  let typing = 0;
  const stopTyping = () => {
    clearInterval(typing);
    typing = 0;
  };
  // Once, the page writes the first line itself. A visitor who is faster takes over.
  function type() {
    let n = 0;
    typing = setInterval(() => {
      line.value = FIRST.slice(0, ++n);
      chips(by("quick-chips"), read(line.value));
      if (n < FIRST.length) return;
      stopTyping();
      setTimeout(() => {
        if (!unborn) return;
        jump();
        line.value = "";
        chips(by("quick-chips"), read(""));
      }, 450);
    }, 32);
  }
  line.addEventListener("focus", () => {
    if (!typing) return;
    stopTyping();
    line.value = "";
    chips(by("quick-chips"), read(""));
    jump();
  });

  // Start --------------------------------------------------------------------------------------
  addEventListener("board", () => {
    // Another project: the card goes along, and keeps only the labels that are there.
    card.labels = card.labels.filter(([name]) => window.BOARD.labels.some(([other]) => other === name));
    settle(card.lane);
    line.placeholder = `Fix the sign-up page !high friday *${window.BOARD.labels.at(-1)[0]}`;
    draw();
    colors = root.style.getPropertyValue("--deep");
    note("project", `You took it to ${window.BOARD.name}`);
  });
  const bar = by("nav");
  const top = () => bar.classList.toggle("stuck", scrollY > 24);
  addEventListener("scroll", top, { passive: true });
  top();

  const first = read(FIRST);
  Object.assign(card, { title: first.title, priority: first.priority, day: first.day, labels: first.labels });
  settle(1);
  lanes.scrollLeft = home.offsetLeft - 20;
  draw();
  colors = root.style.getPropertyValue("--deep");
  note("made", `Created in ${window.BOARD.name}`);

  gsap.registerPlugin(ScrollTrigger);
  gsap.matchMedia().add("(min-width: 1120px) and (min-height: 620px) and (prefers-reduced-motion: no-preference)", () => {
    root.classList.add("trip");
    written = 0;
    write();
    for (const wire of wires) gsap.set(wire, { strokeDasharray: 1, strokeDashoffset: 1 });
    const drawn = gsap
      .timeline({ scrollTrigger: { trigger: "#map", start: "top 75%", end: "bottom 75%", scrub: 0.4 } })
      .to(wires, { strokeDashoffset: 0, stagger: 0.6, ease: "none" });
    ScrollTrigger.create({
      trigger: "#agents",
      start: "top 20%",
      end: "bottom bottom",
      onUpdate: ({ progress }) => {
        const now = clamp((progress - 0.12) / 0.5, 0, 1);
        if (now === written) return;
        const before = written;
        written = now;
        if (before < 0.3 && now >= 0.3) note("claim", "claude claimed it, for you");
        if (before < 1 && now === 1 && !card.accepted) note("agent", "claude left its work for you to review");
        write();
      },
    });
    const y = (el, share) => () => `center ${share * 100}%`;
    legs = stops.slice(1).map((to, i) => {
      const from = stops[i];
      const held = from.closest(".agents-stage") ? by("agents") : null;
      const last = to === stops[MARK + 1];
      return ScrollTrigger.create({
        trigger: i === MARK ? by("giant") : (held ?? from),
        start: i === MARK ? "top 88%" : held ? "bottom 88%" : i === 0 ? "center 40%" : "center 36%",
        endTrigger: i + 1 === MARK ? places[PAST] : last ? by("giant") : to,
        end: i + 1 === MARK ? "bottom 8%" : last ? "clamp(bottom 62%)" : y(to, 0.62),
        onUpdate: place,
        onRefresh: () => {
          at = NaN;
          place();
        },
        onLeave: place,
        onLeaveBack: place,
      });
    });
    sway = gsap.quickTo(carried, "rotation", { duration: 0.5, ease: "power2.out" });
    const rest = () => sway(0);
    ScrollTrigger.addEventListener("scrollEnd", rest);
    at = NaN;
    place();
    if (scrollY < 80) {
      unborn = true;
      show(-1);
      traveler.classList.remove("on");
      type();
    }
    return () => {
      ScrollTrigger.removeEventListener("scrollEnd", rest);
      drawn.kill();
      stopTyping();
      unborn = false;
      legs = [];
      written = 1;
      write();
      root.classList.remove("trip", "parked", "landed");
      traveler.classList.remove("on");
      for (const el of places) el.classList.remove("empty");
    };
  });
  // Fonts move things a little, and the places are measured from the page.
  document.fonts.ready.then(() => ScrollTrigger.refresh());
})();
