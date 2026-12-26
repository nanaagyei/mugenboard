# Website

One page, plain HTML, CSS, and JavaScript with no build step: a kanban board the color of a kanban
card that runs past every edge of the screen, because *mugen* means "without limit". The three
download cards sit in To do; choosing one (a click, or a drag to Done) starts the download and moves it.

- `index.html`, `styles.css`, `main.js`: the page. It follows the system's light or dark look, and
  stays still with reduced motion.
- `shared/facts.js`: the version and links. The Pages workflow writes the latest release's version
  into it; while there is no release the cards lead to the build steps.
- `shared/clips/`: clips of the app, light and dark, as MP4 with a still. `shared/clips.js` plays
  them (only on screen, never with reduced motion).
- `shared/shots/`: app screenshots for the README; the site doesn't publish them.
- `shared/icons/`: the ten app icons, from `mac/tools/make_icon --tiles`. The Linux app carries them too.
- `fonts/`: Unbounded, Instrument Sans, and Newsreader, under the SIL Open Font License (`OFL.txt`).
  They're served from here: the page makes no request to anyone else, and counts no visitors.

## Preview

```bash
python3 -m http.server 4173 --directory site
```

Then open http://localhost:4173/.
