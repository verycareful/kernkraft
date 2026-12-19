# The Markdown preview bundle

The files the preview page loads, served to the apps by name through
`kernkraft_markdown::bundle_file`. The body of the page is what
`kernkraft_markdown::render` writes; the scripts here finish it in the page.

| Path | What | Version | Licence |
|---|---|---|---|
| `preview.js`, `preview.css` | The page's script and stylesheet | | AGPL-3.0-or-later, as kernkraft |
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
