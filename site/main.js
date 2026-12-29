const facts = window.FACTS;
const names = { mac: "Mac", windows: "Windows", linux: "Linux" };

// Downloads. Until there is a release, the same buttons lead to the build steps.
const released = Boolean(facts.version);
const linkFor = (os) =>
  released
    ? `${facts.repo}/releases/latest/download/${facts.files[os]}`
    : `${facts.repo}/blob/dev/BUILDING.md#${facts.build[os] ?? facts.build.windows}`;
/** @type {NodeListOf<HTMLAnchorElement>} */
const downloads = document.querySelectorAll("[data-os]");
for (const a of downloads) {
  a.href = linkFor(a.dataset.os);
  if (!released && a.matches(".btn")) a.textContent = "Build it from source";
}
if (!released) for (const steps of document.querySelectorAll(".platforms small")) steps.remove();
document.getElementById("get-sub").textContent = released
  ? `Version ${facts.version}, free and open source.`
  : "The first release is on its way. Until then, you can build it yourself.";

// The visitor's own system leads. Phones get the section, since the app is for computers.
const agent = navigator.userAgent;
const phone = /Android|iPhone|iPad|Mobile/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1);
const own = phone ? null : /Windows/.test(agent) ? "windows" : /Mac/.test(agent) ? "mac" : /Linux/.test(agent) ? "linux" : null;
const main = /** @type {HTMLAnchorElement} */ (document.getElementById("hero-download"));
if (own) document.querySelector(`[data-platform="${own}"]`).classList.add("own");
if (own && released) main.href = linkFor(own);
main.querySelector("span").textContent = !released ? "Get Mugen" : own ? `Download for ${names[own]}` : "Download";

const copy = document.getElementById("copy");
copy.addEventListener("click", async () => {
  const label = copy.querySelector("span");
  try {
    await navigator.clipboard.writeText(copy.querySelector("code").textContent);
    label.textContent = "Copied";
  } catch {
    getSelection().selectAllChildren(copy.querySelector("code"));
    label.textContent = "Selected";
  }
  setTimeout(() => {
    label.textContent = "Copy";
  }, 1600);
});

// What the released version doesn't have yet says so, until a later one is out.
if (facts.version && facts.version !== "0.3.0") for (const note of document.querySelectorAll(".soon")) note.remove();
