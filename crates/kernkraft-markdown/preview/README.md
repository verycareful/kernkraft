# The Markdown preview bundle

The files the preview page loads, served to the apps by name through
`kernkraft_markdown::bundle_file`. The body of the page is what
`kernkraft_markdown::render` writes; the scripts here finish it in the page.

| Path | What | Version | Licence |
|---|---|---|---|
| `preview.html`, `preview.js`, `preview.css` | The page, its script and its stylesheet | | AGPL-3.0-or-later, as kernkraft |
| `katex/` | KaTeX, with its fonts, for maths | 0.19.0 | MIT, `LICENSES/KaTeX-MIT.txt` |
| `mermaid/mermaid.min.js` | Mermaid, for diagrams | 12.2.0 | MIT, `LICENSES/Mermaid-MIT.txt`; every package inside the build in `LICENSES/Mermaid-bundle-NOTICES.txt` |
| | elkjs inside the Mermaid build, for diagram layout | 0.12.1 | GPL-3.0-or-later (also offered under EPL-2.0), `LICENSES/GPL-3.0-or-later.txt`; source at https://github.com/kieler/elkjs |
| `highlight/` | highlight.js and its GitHub light and dark themes, for code colouring | 11.12.0 | BSD-3-Clause, `LICENSES/highlight.js-BSD-3-Clause.txt` |
| `fonts/outfit_*.ttf` | Outfit, the text face | | OFL-1.1, `LICENSES/Outfit-OFL.txt` |
| `fonts/ibm_plex_mono_*.ttf` | IBM Plex Mono, the code face | | OFL-1.1, `LICENSES/IBMPlexMono-OFL.txt` |

The third-party files and their licence texts are copied unchanged from Kern
Android's `assets/preview/` and `licenses/`
(https://github.com/verycareful/kern-android), so both apps show the same
page. The Mermaid build is Kern Android's: Mermaid with elkjs overridden to a
release offered under GPL-3.0-or-later, made by its
`scripts/mermaid/build.mjs`; the paths named at the top of
`Mermaid-bundle-NOTICES.txt` are that repository's. To update a library,
update it there and copy the file again.

## The page

An app loads `preview.html` with the bundle's folder as its base and talks to
it through `window.kernPreview`:

- `show({ body, hasMath, hasCode, hasMermaid, token })` puts a body from
  `render` in the page, loads KaTeX, highlight.js or Mermaid the first time a
  body needs it, and finishes the body. It returns a promise, and sends one
  `problems` event when done, carrying `token` back if one was given. A show
  that a newer one overtakes stops and sends no event, so the last event is
  always about the last body.
- `setStrings({ imageMissing })` sets the label of an image that cannot load,
  in the app's language; call it before `show`.
- `setTheme({ dark, background, text, muted, accent, surface, border, fontSize,
  textFont, codeFont })` sets the colours (CSS colour strings), the code and
  diagram themes, the body's text size in CSS pixels (16 when not given;
  headings and code scale with it), and the font families for text and code as
  CSS lists of names (Outfit and IBM Plex Mono stay the default and fallback;
  a value with anything but names, spaces, commas, quotes, dots, hyphens and
  underscores is ignored).
- `find(query, { matchCase, wholeWord })` marks every match and returns
  `{ total }`; `findStep(1)` or `findStep(-1)` moves to the next or previous
  one and returns `{ current, total }`; `findClear()` removes the marks.
- `scrollToLine(line)` and `topLine()` go by the blocks' `data-sourcepos`. A
  line may be fractional (12.25 is a quarter of the way through line 12): the
  page goes that far into the block that holds it, in proportion to the lines
  the block spans, and `topLine()` and the `scroll` event say how far into its
  block the top of the page is.
- `onEvent(fn)` hears `{ type: "problems", problems: [{ lines: [a, b], kind:
  "math" | "diagram", message }], token }`, `{ type: "link", href }` for every click
  on a link (the page never follows one) and `{ type: "scroll", line }`.

In a frame, the page takes the same calls as messages from its parent window,
for an app that shows it in a sandboxed iframe it cannot call into (Kern
Desktop): `{ kernPreview: 1, id, method, args }`, where `method` is one of
`show`, `setStrings`, `setTheme`, `find`, `findStep`, `findClear`,
`scrollToLine` and `topLine`. Each call is answered with `{ kernPreview: 1, id,
result }` or `{ kernPreview: 1, id, error }`, and every event is sent as
`{ kernPreview: 1, event }`. The page listens only to its parent window, and
posts with the target origin `*`, since a sandboxed page cannot know its
parent's; the parent checks that a message comes from the frame. A key
pressed in the page does not reach the parent window, so the page also sends
the keys that can be the app's (any with Ctrl, Alt or Meta, and F1 to F12) as
`{ type: "key", key, code, ctrlKey, altKey, shiftKey, metaKey }`; copy, cut,
paste and select all (Ctrl or Meta with C, X, V, A or Insert, no Shift or Alt)
stay with the page. A page that is not in a frame (Kern Android's WebView)
listens to no message and sends no key.

The page has no inline script or style, so the app's content security policy
can forbid both, and should: Markdown may carry raw HTML. Kern Android's
policy is `default-src 'none'; script-src` (the bundle's origin)`;
style-src` (the bundle's origin) `'unsafe-inline'; img-src data:; font-src`
(the bundle's origin) `data:; base-uri 'none'; form-action 'none'`; KaTeX and
Mermaid set inline styles, hence `'unsafe-inline'` for styles only.

## Tests

`preview.test.mjs` tests the script on linkedom's DOM, with small fakes in
place of the three libraries:

    npm ci --ignore-scripts
    node --test preview.test.mjs

`package.json`, `package-lock.json`, `node_modules/` and the test file are
not part of the bundle: `bundle_file` does not serve them.
