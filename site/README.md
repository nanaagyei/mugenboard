# Website

One page, plain HTML, CSS, and JavaScript with no build step. It started as OpenBoard's page; here the
app's theme editor sits in the opening screen, and the whole page wears the theme you set in it.

- `index.html`, `styles.css`, `main.js`: the page, its downloads, and the copy button.
  The "Coming next" section is a promise: move an item up to the features when it ships.
- `theme.js`: the theme editor, with the app's math, over a small window with three projects. The page's
  colors are worked out from the theme in OKLCH: lightness is fixed per role, so text stays readable in
  every hue. The page is always light; the editor's light and dark buttons
  change the small window, as they do in the app. `styles.css` starts with the first project's colors for the moment before it runs; when you
  change that theme or `pageColors`, copy the new values there.
- `shared/facts.js`: the version and links. The Pages workflow writes the latest release's version
  into it; while there is no release the download buttons lead to the build steps.
- `shared/clips/`: clips of the app, light and dark, as MP4 with a still. `shared/clips.js` plays
  them (only on screen, never with reduced motion).
- `shared/shots/`: app screenshots for the README; the site doesn't publish them.
- `shared/icons/`: the app icons, Mugen's and ten in black and white, from `mac/tools/make_icon --tiles`. The Linux app carries them too.
- `fonts/`: Schibsted Grotesk, Newsreader, and the letters of one note in Caveat, under the SIL Open Font
  License (`OFL.txt`). They're served from here: the page makes no request to anyone else, and counts
  no visitors.

## Preview

```bash
python3 -m http.server 4173 --directory site
```

Then open http://localhost:4173/.
