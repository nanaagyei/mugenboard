# Website

One page, plain HTML, CSS, and JavaScript with no build step. The idea: a visitor writes a line, it becomes
a card, and that card goes down the page with them until it drops into the mark beside the downloads. The
app's theme editor sits in the opening screen, and the whole page wears the theme you set in it.

- `index.html`, `styles.css`, `main.js`: the page, its downloads, and the copy button. What the released
  version doesn't have yet carries a `.soon` note; `main.js` removes them all once a version after the one
  it names is out. After that release, delete the notes and that line.
- `trip.js`: the card's trip. Each `.place` holds the card as it looks there, so the page is whole on small
  windows, with reduced motion, and without JavaScript. On a wide window GSAP carries one copy between the
  places. The back of the card lists what the visitor really did to it; nothing of that leaves the page.
- `edges.js`: where two sections meet. Each is a sheet of paper with an edge of its own: torn, zigzag, cut by
  scissors that follow the scroll, or the mark's arches, with pencil shading in between. The edges give way to
  the pointer, the scroll, and the card; with reduced motion they hold still.
- `night.js`: light and dark. The page starts light, whatever the system says, and remembers the choice in this
  browser. The switch is a card on a string that pulls a blind of dark paper over the page (a view transition;
  a plain change where the browser has none, or with reduced motion).
- `shared/vendor/`: GSAP 3.15.1 and its ScrollTrigger, unchanged, served from here. They are free to use
  under [GSAP's own license](https://gsap.com/standard-license), not the MIT license of the rest.
- `theme.js`: the theme editor, with the app's math, over a small window with three projects. The page's
  colors are worked out from the theme in OKLCH: lightness is fixed per role, so text stays readable in
  every hue. The editor's light and dark buttons
  change the small window, as they do in the app. `styles.css` starts with the first project's colors for the moment before it runs; when you
  change that theme or `pageColors`, copy the new values there.
- `shared/facts.js`: the version and links. The Pages workflow writes the latest release's version
  into it; while there is no release the download buttons lead to the build steps.
- `shared/grain-paper.svg`: the grain of the colored sheets. The editor's Grain dial sets how strong it is.
- `shared/clips/`: clips of the app, light and dark, as MP4 with a still. `shared/clips.js` plays
  them (only on screen, never with reduced motion).
- `shared/shots/`: app screenshots. The page and the README use the `.webp` ones; only those are published.
- `shared/icons/`: the app icons, Mugen's and ten in black and white, from `mac/tools/make_icon --tiles`. The Linux app carries them too.
- `fonts/`: Schibsted Grotesk, Newsreader, and the letters of one note in Caveat, under the SIL Open Font
  License (`OFL.txt`). They're served from here: the page makes no request to anyone else, and counts
  no visitors.

## Preview

```bash
python3 -m http.server 4173 --directory site
```

Then open http://localhost:4173/.
