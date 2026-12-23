# Changelog - kernkraft

All notable changes documented here. Format: [Keep a Changelog](https://keepachangelog.com/), with one deviation: dated release entries are timestamped to the minute with timezone (`YYYY-MM-DD HH:MM (TZ)`).

## [0.3.1.0] - 2026-12-23 15:38 (IST)

An application can list the actions that installed KDE service menus offer for a selection of files, and run one of them ([#97](https://github.com/verycareful/kernkraft/issues/97)). Programs use service menus to add their own actions to a file manager's context menu.

### Added
- `kernkraft-xdg-apps`: `service_actions` lists the actions that apply to a selection, each with its ID, name, icon and submenu title. It reads `*.desktop` files in `kio/servicemenus` under each XDG data directory, the user's first; the first file of a name hides the later ones, and `Hidden=true` hides them without adding anything. Listing runs nothing, and nothing reads a service menu until an application asks.
- A service menu is used only when its file is executable or owned by root, as in KDE. A file that is not trusted or not usable, and an action without a group, a `Name` or an `Exec`, is returned with the reason and hides no other. A menu whose `TryExec` program is missing is not listed.
- A menu is matched by the type of the files (`MimeType`, `ExcludeServiceTypes`, with KDE's wildcards), their number (`X-KDE-RequiredNumberOfUrls`, `X-KDE-MinNumberOfUrls`, `X-KDE-MaxNumberOfUrls`) and the protocol (`X-KDE-Protocol`, `X-KDE-Protocols`).
- `kernkraft-xdg-apps`: `run_service_action` runs an action by its ID. It reads the file again and checks the trust rule and the match again, so what runs is the file as it is at that moment. A program that fails at once is reported as for an application.
- In a service menu `%u` and `%U` give paths, as in KDE, where an application gets `file://` URLs. An `Exec` without a file code starts once per file with the path at the end. Paths are made absolute, and the program starts in the menu's `Path` (`~` is the home directory), else in the folder of the first file.
- `kernkraft-tauri`: the commands `service_actions(paths)` and `run_service_action(id, paths, terminal)`, both allowed by the default permission set, and the error kinds `UntrustedServiceMenu`, `UnknownServiceAction`, `ServiceActionNotOffered` and `ServiceActionProgramMissing`.
- KDE runs an `Exec` that uses shell syntax through `sh`. Here `Exec` follows the Desktop Entry Specification, as for applications, so a menu written as `sh -c 'several words'` fails.
- A menu without a `MimeType`, such as an old one with only `ServiceTypes`, is reported and not used, and the `kservices5` folders are not read.

### Changed
- `AppsError` of `kernkraft-xdg-apps` has four new variants, with the names of the error kinds above, so a `match` that lists every variant needs them.

### Tests
- `kernkraft-xdg-apps`: types and wildcards, each key, trust and root ownership, which file of a name wins, unusable files and a FIFO in the folder, awkward and relative paths, the URL codes, the working directory, an action whose file changed since it was listed, a missing `TryExec` program, a folder that cannot be listed, and `Exec` lines that would misuse the path.
- `kernkraft-tauri`: an action listed and run by its ID, the event of one that fails at once, and both commands through the IPC.

### Results
3709 tests across 174 suites, all passed (511s, CachyOS Linux x86-64, rustc 1.99.1). `kernkraft-code` and `kernkraft-jni` are counted twice, with the grammars and without.

## [0.3.0.0] - 2026-12-22 20:04 (IST)

Markdown previews, code colours and syntax checks for both Kern apps, in one place, and compacted PDFs that are small.

### Added
- `kernkraft-markdown` (new): renders CommonMark and GitHub Flavored Markdown (tables, strikethrough, task lists, web addresses as links, footnotes and inline footnotes, alerts), maths, Mermaid diagrams, emoji shortcodes and heading ids, with `data-sourcepos` on every block. It uses a parser of my own: every CommonMark spec example and the GFM examples pass, and deep or long input parses in linear time. Front matter shows as a table; front matter that is not valid YAML, is not a list of keys and values, or is too large once its aliases are expanded is shown as written and reported as a problem.
- Lists, quotes and alerts take their direction from their first letter, so right-to-left text reads right to left.
- Local images, in Markdown or in a raw HTML `<img>` tag, are inlined as `data:` URIs: at most 15 MiB each and 32 MiB for all the images of one document (`Limits::max_image_bytes`, `Limits::max_total_bytes`), each file read once however often it is used. Nothing on the network is fetched. Missing, remote, unsupported and too-large images, and links to missing files or headings, are reported on their lines.
- `source_spans`: the Markdown syntax of a source, for an editor's colours.
- The preview bundle (KaTeX, highlight.js, Mermaid, fonts) with its licences, served by name, and the preview page's script: maths and diagram errors reported with their source lines, find, line sync to a part of a line, the app's colours, fonts and text size, links handed to the app, and, for a page in a frame, calls by message and the app's keys passed on. It removes `meta` and `base` elements from a document's raw HTML, so a document cannot move the page to another address. Each show may carry a token that its problems event carries back.
- `kernkraft-syntax` (new): the first syntax error in JSON, TOML, YAML or XML, as a byte range on character boundaries; `utf16_offsets` turns byte offsets into the UTF-16 units editors count. YAML is read without expanding aliases. XML nested more than 256 deep is an error, and so is XML whose entities expand to over 1 MiB more than the text itself.
- `kernkraft-code` (new): names the language of a file from its name, extension or MIME type (152 languages) and colours any range of an open file. An app opens the text once as a `CodeDocument` and passes on each edit, and what was read is kept, so a question after an edit does not work through the whole text again ([#90](https://github.com/verycareful/kernkraft/issues/90)). An edit or a question names the revision it is about, and a wrong one is refused.
- `kernkraft-code` finds syntax errors, at most 100 for a text, in Rust, Python, JavaScript, JSX, TypeScript, TSX, C, C++, C#, Go, Java, Kotlin, Swift, Ruby, PHP, shell scripts, HTML, Angular templates, CSS, SQL, MySQL, PostgreSQL and Lua. The other languages are coloured and not checked, `.h` files and the other SQL dialects among them.
- An answer about code says whether it is `complete`. One question works for about 1.5 seconds at most, and a text over 1,000,000 UTF-16 units is neither coloured nor checked. When `complete` is false, an answer without errors does not mean that the text has none. A language that is not checked answers no errors and `complete`.
- The feature `grammars` of `kernkraft-code` and `kernkraft-jni`, on by default, holds the tree-sitter grammars; `kernkraft-tauri` always has them ([#92](https://github.com/verycareful/kernkraft/issues/92)). Without it the languages those grammars read are plain text and no code is checked for errors, and the JNI library is 17.6 MB instead of 58.8 MB (stripped, x86-64 Linux).
- `kernkraft-pdf`: `rewrite` and `save_rewrite` write a whole new file in the form the source had, as `compact` did before.
- `kernkraft-tauri`: the commands `markdown_render`, `syntax_check`, `code_language`, `code_open`, `code_edit`, `code_highlight`, `code_check` and `code_close`, and the `kern-preview` scheme with its content policy. The default permission set allows the new commands. A code document closes with its window.
- `kernkraft-jni`: `nativeRender`, `nativeSourceSpans`, `nativeSyntaxCheck`, `nativeCodeLanguage`, `nativeCodeOpen`, `nativeCodeEdit`, `nativeCodeHighlight`, `nativeCodeCheck` and `nativeCodeClose` in `dev.kern.markdownbridge.KernkraftMarkdown`.
- `NOTICE` and the licence texts of the preview bundle, the grammars, the syntax definitions and the ported editor modes. The Mermaid build holds elkjs, used under GPL-3.0-or-later.

### Changed
- **Breaking:** `compact` and `save_compact` of `kernkraft-pdf` no longer keep the form of the source. They write object streams and a cross-reference stream, and deflate streams that had no filter where that is smaller, except the XMP metadata; streams that have a filter are not compressed again ([#85](https://github.com/verycareful/kernkraft/issues/85)). The compact operations of `kernkraft-pdf-engine`, `kernkraft-tauri` and `kernkraft-jni` do the same. Over 100 PDF files of a Linux system, mostly TeX graphics and manuals, this saved 22.5% in total and 2.4% at the median, where it saved 0.1% in total before; 6 files that were already packed grew, by at most 1.16%. Call `rewrite` or `save_rewrite` to keep the form; merge, extract and split do.
- A compacted copy is at least PDF 1.5. A PDF/A-1 file is no longer PDF/A-1 once compacted, because that standard allows neither object streams nor cross-reference streams.

### Fixed
- `kernkraft-tauri`: a PDF whose window closed while it was being opened stayed open. It is now closed.

### Security
- In a PDF that encrypts its strings but not its streams, new or edited objects are no longer written into object streams, where their strings would be readable.

### Tests
- `kernkraft-markdown`: every CommonMark spec example and the GFM examples; front matter, direction, images (budgets, lines, HTML tags, special files), links, spans, the bundle; hostile inputs timed at two sizes to show linear time.
- `kernkraft-syntax`: each format's errors and offsets; YAML aliases and XML entities that would expand without bound; XML nesting past the limit; malformed input.
- `kernkraft-code`: random edits in every language give the same result as opening the edited text anew; colours against `tree-sitter-highlight`; deep nesting and texts that run out of time; the build without the grammars.
- `kernkraft-pdf`: compacted pages are drawn and compared pixel for pixel with the original; merge, extract and split keep the form of a source with a cross-reference table; encrypted and damaged files go through both writers.
- The preview script on linkedom's DOM: errors, find, frame messages, keys, theme, line sync, `meta` and `base` dropped, an overtaken show, diagrams drawn one at a time.
- `kernkraft-tauri` and `kernkraft-jni`: the new commands and exports through their interfaces; a window that closes while a document opens.

### Results
3685 tests across 173 suites, all passed (556s, CachyOS Linux x86-64, rustc 1.99.1). `kernkraft-code` and `kernkraft-jni` are counted twice, with the grammars and without.

## [0.2.13.0] - 2026-12-18 17:18 (IST)

An application can ask whether the file at a path is the file a stamp was taken of, so it can follow a document that another program renamed ([kern-desktop#49](https://github.com/verycareful/kern-desktop/issues/49)).

### Added
- `kernkraft-tauri`: the command `same_file(path, stamp)`. It answers `true` when the file at `path` (symlinks followed) has the device and inode the stamp was taken of, whatever its name and contents are now, and `false` when nothing is there (no entry, or a parent that is no longer a folder). A stamp that does not decode is `InvalidArgument`, as for `text_check`. It takes the stamp of a text file or of a PDF, and the stamp stays opaque to the application. It is listed in `COMMANDS`, registered with the plugin and granted by `kernkraft-tauri:default`; the permissions `allow-same-file` and `deny-same-file` are new.
- A rename keeps the file and changes its ctime, so `text_check` answers `changed` for a file that was only renamed. With `same_file`, a file renamed by another program is the same file at its new name, and an editor's save by rename (the old file moved to `notes.txt~`, a new `notes.txt` written) is told apart: `false` for `notes.txt`, `true` for `notes.txt~`.
- An inode number freed by a deleted file can be given to a new one, so `true` is possible for a file that was deleted and then replaced. Ask only about a path the file has reason to have moved to, such as one a folder watch reported as a rename.

### Tests
- `kernkraft-tauri` (`tests/text.rs`): a file renamed by another program is the same file at its new name and there is nothing at the old name; a save by rename is told apart from a rename, and the moved file is still the same one; a file written in place is `changed` for `text_check` and still the same file; a stamp that does not decode is refused.
- `kernkraft-tauri` (`tests/pdf.rs`): the stamp of an open PDF finds its file after another program renames it.
- `kernkraft-tauri` (`tests/ipc.rs`): the command through the IPC answers `true`, `false` and `InvalidArgument`.

### Results
3144 tests across 119 suites, all passed (280s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.12.16] - 2026-12-18 11:42 (IST)

A PDF file that fits a size the application sets is read into memory once when it is opened, instead of by offset as it is used ([#55](https://github.com/verycareful/kernkraft/issues/55)).

### Added
- `kernkraft-pdf`: `OpenOptions::memory_open_limit`, in bytes. `Document::open` reads a file no larger than it into memory in one read; a larger file is read by offset as before, and so is every file when the limit is 0.
- `kernkraft-pdf`: `FileSource::read_all`, the first `len` bytes of an opened file as a `MemorySource`. A file that became shorter is `ExternalModification`.

### Changed
- `OpenOptions` has a new field, so a caller that builds it with a struct literal sets `memory_open_limit` (0 reads by offset as before). `kernkraft-tauri` sets 64 MiB, the limit of one decoded object stream there, and `kernkraft-jni` sets 32 MiB. A document of that size holds its bytes until it is closed.
- A file read into memory is one copy taken at open: a change to the file on disk afterwards does not reach the document, and a save still refuses a file whose stamp changed.
- `MemorySource` shares the vector it is given, so a file read whole is not held twice.

### Fixed
- Where each read is slow, opening a file and reading its text took seconds, because the structure walk makes about 13,000 reads of 4 KiB for a 2,541-element tagged document ([#55](https://github.com/verycareful/kernkraft/issues/55)). On a path with 2.9 ms a read, 200 object loads took 1.3 s by offset and 3 ms from memory. On an Android phone (aarch64), `TextExtractor::new` of a 3.8 MB tagged document took 50 to 96 ms by offset on app storage and 33 to 36 ms from memory; on the desktop, 15.5 ms and 6.0 ms. A 4 KiB read on that phone cost 11 to 235 µs on app storage and about 5 µs on shared storage, so the gain on fast storage is tens of milliseconds.

### Tests
- `kernkraft-pdf`: a file of exactly the limit is read into memory and still reads after it is emptied; a file one byte over is read by offset and gives `ExternalModification` once emptied; a limit of 0 reads by offset; both ways give the same objects.
- `kernkraft-pdf`: `read_all` holds every byte, gives an empty source for an empty file, stops at the size the file had when opened, and reports a file that shrank.
- `kernkraft-pdf-engine`: text, a rendered picture and a save are the same under and over the limit; an emptied file still reads after a memory open and is `ExternalModification` after an offset open; a file changed after a memory open is refused at save.

### Results
3138 tests across 119 suites, all passed (282s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.12.15] - 2026-12-18 08:52 (IST)

A program launched from an application list is no longer killed when the process that launched it exits ([#78](https://github.com/verycareful/kernkraft/issues/78)). Still alpha.

### Fixed
- A launched program's standard error was a pipe that only the launching process read. Once that process exited, the program's next write to standard error ended it with `SIGPIPE` (exit status 141), at any time after the launch and not only within `LAUNCH_FAILURE_WINDOW`: a command line that opens a file and exits, or an application closed after it opened a file in an editor, could take the program down with it ([#78](https://github.com/verycareful/kernkraft/issues/78)).

### Changed
- A launched program's standard error is an anonymous memory file (`memfd_create(2)`, Linux 3.17), which needs no reader, so the program can write to it after the launcher has exited and never blocks on it. It is not sealed and has no size set, so the program can open it again by path (`> /dev/stderr`, `>> /dev/stderr`) as it can a pipe. A failure within `LAUNCH_FAILURE_WINDOW` is reported as before, with the first `LAUNCH_STDERR_KEPT` bytes; `LaunchFailure`, `LaunchReport` and the two public constants are unchanged.
- The thread that reaps a launched program only waits for it to exit. The poll loop and the pidfd (Linux 5.3) are gone.
- A program that writes to standard error without end holds that much memory until it exits, and a program that opens its standard error again with `>` empties the file, so what it wrote before is not in a failure report.

### Tests
- `kernkraft-xdg-apps`: a program started by a launcher that has already exited writes to standard error and ends with exit status 0, not 141; a program opens its standard error again with `>` and `>>`, and the report holds both lines; the file read back at its kept length, and after it was opened again by path with `>` and with `>>`.

### Results
- 3126 tests across 118 suites, all passed (278s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.12.14] - 2026-12-18 08:46 (IST)

A project that already holds an older `zune-jpeg` in its `Cargo.lock` gets the version `kernkraft-thumb` needs ([#79](https://github.com/verycareful/kernkraft/issues/79)). Still alpha.

### Fixed
- The workspace requires `zune-jpeg` 0.5.17, the first version with `JpegScale`, `jpeg_set_scale`, `scaled_dimensions` and `output_dimensions`, which `kernkraft-thumb` uses to decode a JPEG at a reduced size. It accepted any 0.5 before, so a lock entry older than 0.5.17 was kept when a project moved to a newer kernkraft, and `kernkraft-thumb` did not compile ([#79](https://github.com/verycareful/kernkraft/issues/79)). Cargo now moves such an entry up to 0.5.17 on the next build.

### Results
- 3121 tests across 118 suites, all passed (278s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.12.13] - 2026-12-17 18:30 (IST)

Drawing a page again, or the next one with the same fonts, does not read its fonts again ([#13](https://github.com/verycareful/kernkraft/issues/13)). Still alpha.

### Added
- `kernkraft-font`: `SharedProgram`, a font program parsed once and kept with its bytes, and `FontList::id`.

### Changed
- The fonts of a document are kept between renders with the glyphs drawn from them, up to 64 MiB of font programs, the one used longest ago dropped first ([#13](https://github.com/verycareful/kernkraft/issues/13)). A font that could not be read because a file read failed is read again on the next render.
- `yoke` is a direct dependency. `getrandom` is 0.4.4 and `unicode-script` 0.5.9.

### Tests
- `kernkraft-font`: a shared program against `Program` at three weights and from another thread; the ids of lists.
- `kernkraft-pdf`: the store's bound and order; a page drawn twice; a font changed by an edit; a font drawn with a list, without it and with it again; a face file that is missing for one render.

### Results
- 3121 tests across 118 suites, all passed (296s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.12.12] - 2026-12-17 18:24 (IST)

A photo's thumbnail is made without decoding the photo at full size ([#16](https://github.com/verycareful/kernkraft/issues/16)). Still alpha.

### Changed
- A JPEG is decoded at the smallest eighth of its size that covers the thumbnail ([#16](https://github.com/verycareful/kernkraft/issues/16)). The shorter side of a thumbnail can differ by one pixel from that of a full decode.
- The raster decodes that run at once share 512 MiB; one waits until it fits.
- `zune-jpeg` is 0.5.17 and `zune-core` 0.5.5.

### Tests
- `kernkraft-thumb`: a large JPEG against its full decode, a grey one, and one turned by its EXIF orientation; the choice of size; the budget.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.11] - 2026-12-17 18:24 (IST)

A page drawn for the desktop is copied once on its way out ([#19](https://github.com/verycareful/kernkraft/issues/19)). Still alpha.

### Added
- `Engine::render_picture`: the fields `Engine::render` answers, with the picture itself, for a caller with no buffer of its own.

### Changed
- `pdf_render` uses it, so it holds two copies of the pixels, where it held three ([#19](https://github.com/verycareful/kernkraft/issues/19)).

### Tests
- `kernkraft-pdf-engine`: the same fields and bytes as `render`; a bad request refused; a cancelled job.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.10] - 2026-12-17 18:24 (IST)

Opening a file does not read every desktop file again ([#14](https://github.com/verycareful/kernkraft/issues/14)). Still alpha.

### Added
- `AppRegistry::is_current`: whether a new load would read the same files. It compares the applications folders, the desktop files, the `mimeapps.list` files, the places `TryExec` programs are looked for, and `PATH`.

### Changed
- The plugin keeps one registry and loads it again only when it is not current, or after a default is set ([#14](https://github.com/verycareful/kernkraft/issues/14)). One that read a file modified less than 2 seconds before is loaded again on its next use.

### Tests
- `kernkraft-xdg-apps`: an edit, an added, a removed and a replaced file; a `mimeapps.list`, an applications folder, a `TryExec` program and the target of a dangling symlink that appear; a program in `PATH` made executable; another `PATH`; a file modified just before the load.
- `kernkraft-tauri`: an application installed and a default changed after a lookup.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.9] - 2026-12-17 18:24 (IST)

Opening a text file holds one copy of it while it is decoded ([#21](https://github.com/verycareful/kernkraft/issues/21)). Still alpha.

### Changed
- A file is read into a buffer of its size, and UTF-8 text is made of those bytes without a copy; its BOM and the CR of each CR LF are removed in place. Other text is copied once ([#21](https://github.com/verycareful/kernkraft/issues/21)).

### Tests
- `kernkraft-text`: every kind of line break in mixed text and in text that is not UTF-8, and a CR LF file with a BOM.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.8] - 2026-12-17 18:24 (IST)

`dir-changed` names the entries that changed, so a view need not list the whole folder again ([#22](https://github.com/verycareful/kernkraft/issues/22)). Still alpha.

### Added
- `DirEvent` has `changed`, the entries that changed other than by a rename inside the folder, and `relist`, set when the folder must be listed again: past `MAX_CHANGED` (4096) names, after lost events, or for a change of the folder itself ([#22](https://github.com/verycareful/kernkraft/issues/22)). Both are left out of the JSON when empty. Rust code that builds a `DirEvent` must set them.

### Changed
- An entry whose move out is still unpaired when an event is sent is reported in that event, where it waited for the next.

### Tests
- `kernkraft-tauri`: a file written slowly among 200 others named alone; moves in and out; a changed entry that is then renamed; more names than the cap; a change of the folder itself; the field over IPC.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.7] - 2026-12-17 18:24 (IST)

Listing volumes reuses one system bus connection ([#18](https://github.com/verycareful/kernkraft/issues/18)). Still alpha.

### Changed
- Volume listings and actions share one `Udisks`, where each call opened two connections. It is dropped when a call over it fails, and the next call connects again ([#18](https://github.com/verycareful/kernkraft/issues/18)).
- The connection for mount, unmount, eject and power off is opened by the first of them.

### Tests
- `kernkraft-tauri`: a connection reused until a call fails, and none kept after a failed connect.
- `kernkraft-volumes`: a `Udisks` that lists adds one connection to the bus.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.6] - 2026-12-17 18:24 (IST)

A theme change no longer starts `fc-match` for fonts it has asked about ([#17](https://github.com/verycareful/kernkraft/issues/17)). Still alpha.

### Changed
- fontconfig is asked about each font family once, until the theme sources are read again. A preference change after the first payload starts no `fc-match` for a family already asked about ([#17](https://github.com/verycareful/kernkraft/issues/17)).
- A font installed while the application runs is picked up when a theme source next changes or at the next start, where it was at the next preference change.

### Tests
- `kernkraft-tauri`: a family asked about once until the answers are cleared.
- `kernkraft-theme`: the fontconfig defaults used when every other family is refused, and the Kern fonts when there are none.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.5] - 2026-12-17 18:24 (IST)

A search reads the metadata of the entries it finds, not of every entry it passes ([#15](https://github.com/verycareful/kernkraft/issues/15)). Still alpha.

### Added
- `kernkraft_fs::scan_where` and `Candidate`: a scan with a filter that sees each entry's name and type before its metadata is read.

### Changed
- Name search and the Documents walk use it, so an entry that does not match costs no `lstat` ([#15](https://github.com/verycareful/kernkraft/issues/15)). `list_dir` passes over hidden names before it reads their metadata.

### Tests
- `kernkraft-fs`: what the filter is offered, in order, and what comes back; no metadata read of an entry it refuses.
- `kernkraft-tauri`: the comparison in lower case without a copy, against the one with.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.4] - 2026-12-17 18:24 (IST)

Copies are made by the kernel where it can, and a move to another disk survives a crash right after it ([#20](https://github.com/verycareful/kernkraft/issues/20)). Still alpha.

### Changed
- A copied file goes through `copy_file_range(2)` in 1 MiB steps, so btrfs and XFS can share its blocks. Where the kernel cannot copy a pair of files, one buffer is used for the whole transfer, where each file had a new one of 1 MiB ([#20](https://github.com/verycareful/kernkraft/issues/20)).

### Fixed
- **A crash right after a move to another disk could lose the moved names**: the copied files were synced before the source was deleted, but not the folders that hold their names. They are now, and so are those of the copy an undo makes. A folder that can be written to but not read is synced with its whole file system.

### Tests
- `kernkraft-fs`: a file of several chunks and files of sizes around the page and chunk sizes copied byte for byte; a procfs file, which the kernel copies nothing of; a folder without read permission synced; the file named when there is no room left.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.3] - 2026-12-17 18:24 (IST)

The CI test step has time to finish. Still alpha.

### Changed
- The test step of CI may take 30 minutes, where it took about 14 of the 15 it had and some runs stopped with no test failed.

### Results
- Covered by the full run of 0.2.12.13, which holds this change.

## [0.2.12.2] - 2026-12-17 12:15 (IST)

A file or folder whose name is not UTF-8 keeps the bytes of its name when both are kept ([#65](https://github.com/verycareful/kernkraft/issues/65)). Still alpha.

### Fixed
- **Keep-both replaced the bytes of a name that is not UTF-8** ([#65](https://github.com/verycareful/kernkraft/issues/65)): each byte that could not be read became U+FFFD, and the new entry got no number, so a move renamed the file it moved. `caf\xe9.txt` now gives `caf\xe9 (2).txt`, in a copy or move with keep-both and in a copy into the item's own folder.

### Tests
- `kernkraft-fs`: duplicate, keep-both copy and keep-both move of names that are not UTF-8 (a file, a folder, a dotfile, an extension that is not UTF-8), and a second copy taking `(3)`; a 255-byte name of such bytes; the number put into a name's bytes.

### Results
- 3069 tests across 116 suites, all passed (276s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.12.1] - 2026-12-17 12:03 (IST)

A file whose name is close to 255 bytes long can be trashed, and copied or moved with both files kept ([#64](https://github.com/verycareful/kernkraft/issues/64)). Still alpha.

### Changed
- `unique_name` returns `Result<String, FsError>`, where it returned `String`. This breaks a caller of it.
- A numbered name that would pass 255 bytes has the part before the number cut to fit, at a UTF-8 boundary: `name (2).txt` keeps the number and the extension. An extension too long to keep so is cut with the rest of the name. Keep-both gives such a name to the new entry.
- An item whose name is 246 bytes or more is held in the trash under a name cut to 245 bytes, so that its `.trashinfo` file can be named. `Path=` holds the whole name, and a restore gives it back.

### Fixed
- **Keep-both never returned for a name of 252 bytes or more** ([#64](https://github.com/verycareful/kernkraft/issues/64)): every numbered name was too long to look up, and each was counted as taken. Copying such a file into its own folder was enough.
- **A name of 246 bytes or more could not be trashed** ([#64](https://github.com/verycareful/kernkraft/issues/64)): the call failed with `ENAMETOOLONG` on the info file.
- **The search for a free name could go on without end**: any lookup that failed, other than on a name that is not there, counted the name as taken. It is now `FsError::Io`, reported for that item of a copy or move.

Keep-both on a name that is not UTF-8 still replaces the bytes it cannot read ([#65](https://github.com/verycareful/kernkraft/issues/65)).

### Tests
- `kernkraft-fs`: keep-both copy, move and duplicate of names at 255 bytes (one-byte and three-byte characters, a long extension, a folder); trashing and restoring such names, a second item of the same name and a name that is not UTF-8; `unique_name` cutting a taken name and returning a lookup's error; the cut of a numbered name.

### Results
- 3065 tests across 116 suites, all passed (277s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.12.0] - 2026-12-17 11:43 (IST)

`Symbol` and `ZapfDingbats` that are not embedded are drawn whole on every platform, from two fonts the library now carries ([#63](https://github.com/verycareful/kernkraft/issues/63)). Still alpha.

### Added
- **URW's "Standard Symbols PS" and "Dingbats" fonts**, compiled into `kernkraft-pdf` (about 41 KB, SIL Open Font License 1.1, listed in `NOTICE`). They draw all 188 characters of `Symbol` and all 187 of `ZapfDingbats`, with no font list from the application as well as with one, and are reported as `FontSubstituted` under those two family names.

### Changed
- A `Symbol` (or `SymbolMT`) or `ZapfDingbats` that is not embedded takes a face of the application's list only when the list has one of its families (`Symbol`, `Standard Symbols PS`, `Standard Symbols L`; `ZapfDingbats`, `Dingbats`, `D050000L`), and the carried font otherwise. It was drawn from the face of the list with the most of its characters. Another font named like a symbol font still is.
- With no font list, the text of these two fonts is drawn, where it was reported as `FontUnavailable`.

### Fixed
- **Characters of `Symbol` and `ZapfDingbats` were left out on Android** ([#63](https://github.com/verycareful/kernkraft/issues/63)): no single face of a phone has them all, so 49 of `Symbol`, the card suits among them, and 8 of `ZapfDingbats` were not drawn. With the fonts of a phone, rendered on a desktop, none is left out.

### Tests
- `kernkraft-pdf`: every character of both fonts drawn with no font list; the carried font before a face of another family, after a face of its own, and in place of a face that cannot be read; a carried glyph fitted to the stated width; the choice by coverage kept for other symbol fonts, which have no carried face.

### Results
- 3054 tests across 116 suites, all passed (279s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.10] - 2026-12-17 11:16 (IST)

A Type 1 font taken in place of a font that is not embedded draws its text ([#62](https://github.com/verycareful/kernkraft/issues/62)). Still alpha.

### Fixed
- **A Type 1 substitute face drew nothing** ([#62](https://github.com/verycareful/kernkraft/issues/62)): a substitute's glyphs were found through its `cmap`, which a Type 1 program does not have. They are now found by the character each of the face's glyph names stands for, and, for a code no character leads to, by the name the PDF's encoding gives it. A name with no suffix is taken before one with (`A` before `A.alt`), and a dingbats face's numbered names are read by the Zapf Dingbats glyph list. With TeX Live's `usyr.pfb` and `uzdr.pfb`, all 188 named `Symbol` codes and all 187 named `ZapfDingbats` codes are drawn, where none were.
- **A regular Type 1 face standing in for a bold font was not emboldened** ([#62](https://github.com/verycareful/kernkraft/issues/62)): its stem could not be measured, for the same reason.
- The issue also names bare CFF faces. A font list does not index a bare CFF file, so one was never a substitute.

### Tests
- `kernkraft-pdf`: a Type 1 face as the substitute, one test each for a glyph found by its character, by a suffixed name, by the PDF's name, the order between them, a code named `.notdef`, a dingbats face's numbered names, a composite font, and emboldening to the font's stem.

### Results
- 3050 tests across 116 suites, all passed (278s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.9] - 2026-12-17 00:07 (IST)

The volume watcher's UDisks2 test no longer fails when the machine mounts or unmounts something while it runs ([#60](https://github.com/verycareful/kernkraft/issues/60)). The library does not change. Still alpha.

### Fixed
- **A mount during the `private_bus` test of `kernkraft-volumes` failed it** ([#60](https://github.com/verycareful/kernkraft/issues/60)): the test gave the watcher its own process's mount table, so a mount or unmount anywhere on the machine made a callback where the test expects silence, and could stand in for one it expects from the bus.

### Tests
- `kernkraft-volumes`: `private_bus` watches the mount table of an idle private mount namespace, so every callback it sees comes from the bus. It now needs `unshare(1)`, as the mount tests do. The namespace helper is shared by both test files.

### Results
- 3040 tests across 116 suites, all passed (275s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.8] - 2026-12-16 23:54 (IST)

A file whose name is 241 to 255 bytes long can be saved, created and copied ([#59](https://github.com/verycareful/kernkraft/issues/59)). Trashing such a name, and keeping both files when it clashes, still fail ([#64](https://github.com/verycareful/kernkraft/issues/64)). Still alpha.

### Changed
- `PrivateCache::stage_copy` keeps the bytes of a name that is not UTF-8, where it wrote U+FFFD for each one it could not read. An extension too long to keep beside the random part is cut with the rest of the name.

### Fixed
- **A file with a long name could not be saved, created or copied** ([#59](https://github.com/verycareful/kernkraft/issues/59)): a temp file is named after its target with more text around it, which passed the 255 bytes a file name may have, so the call failed with 'File name too long'. This started at 241 bytes, or 81 characters of Chinese, Japanese or Korean. The name inside a temp name is now cut at a character boundary to fit, for saves, new files, copies, links put over an entry and staged copies.
- A temp file that cannot be created is reported under the path of its target, not of the folder or the temp name. A staged copy still names the cache folder.

### Tests
- `kernkraft-fs`: 255-byte names of one-byte characters, of three-byte characters and of bytes that are not UTF-8, saved new and over, copied new and over, replaced by a link and staged; `create_file_with` at 255 bytes; an extension too long to keep; the path named when a folder cannot be written; the cut itself.

### Results
- 3040 tests across 116 suites, all passed (274s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.7] - 2026-12-16 23:38 (IST)

What a byte-order mark at the start of `hyprtoolkit.conf` does is documented and tested ([#58](https://github.com/verycareful/kernkraft/issues/58)). No behaviour changes. Still alpha.

### Changed
- `parse_hyprtoolkit`'s documentation says a byte-order mark is not removed, as hyprlang does not remove it: it stays part of the first line, so a key on that line is ignored and listed, and the hypr* programs do not read it either.

### Tests
- `kernkraft-theme`: a file starting with U+FEFF reads its second key, leaves the first one unset and lists the first line in `ignored`.

### Results
- 3027 tests across 116 suites, all passed (281s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.6] - 2026-12-16 23:26 (IST)

New Chinese, Japanese and Korean text is set in the glyph forms of its language. Still alpha.

### Fixed
- **New Chinese and Korean text was drawn with Japanese glyph forms** ([#57](https://github.com/verycareful/kernkraft/issues/57)): it went into the first face that covered it, which in `NotoSansCJK.ttc` is Noto Sans CJK JP. Of the faces that have all of the text, one made for its language is now taken: by the region in the family name (`JP`, `KR`, `SC`, `TC`, `HK`) or, for a name with none, by the code pages of its `OS/2` table. Text with no language, or no face for it, is set as before.

### Added
- `TextStyle::with_language` (a BCP 47 tag), and `language` on the `editText` and `addText` requests. Without it the document catalog's `Lang` is used. A language counts before the face the block's own font was made from.
- `FaceInfo::code_page_range` and `FontList::in_style_order`.

### Tests
- kernkraft-pdf: the member each language tag takes; the catalog's `Lang` and a tag over it; code pages against family names; text with no CJK character; added text; a named family.
- kernkraft-font: the code page range of an indexed face; every face in style order.
- kernkraft-pdf-engine: `language` from the request.

### Results
- 3026 tests across 116 suites, all passed (276s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.5] - 2026-12-16 22:58 (IST)

`NOTICE` has its entry for Adobe's CMap resources and holds each licence text once. No code changes. Still alpha.

### Fixed
- **`NOTICE` had no entry for Adobe's CMap resources** ([#61](https://github.com/verycareful/kernkraft/issues/61)): section 5, for `crates/kernkraft-pdf/src/font/data/cmaps.rs` (BSD-3-Clause), was missing from 0.2.0.0 on, so nothing said which file Appendix C covers. It names the file, the two Adobe repositories its data comes from, the holder and the licence.
- **`NOTICE` held a second copy of the Apache License 2.0** inside section 4, and a stray `Appendix C.` line before section 6. Both are removed; the licence stays as Appendix B.

### Results
- 3007 tests across 116 suites, all passed (278s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.4] - 2026-12-16 22:42 (IST)

`Symbol` and `ZapfDingbats` text that a file does not embed is drawn on Android, and `ZapfDingbats` is read as characters everywhere. Still alpha.

### Fixed
- **`Symbol` and `ZapfDingbats` text was not drawn on Android** ([#56](https://github.com/verycareful/kernkraft/issues/56)), which has none of the font families a substitute was looked for in. When the list has none of them, the face with the most of the font's characters now draws it, and is reported as `FontSubstituted`. One face draws the whole font: a character it lacks is left out and reported as `GlyphMissing`.
- **`ZapfDingbats` glyph names had no text**, so without a `ToUnicode` map its text was read as U+FFFD, and a substitute face, which finds its glyphs by character, drew none of it, on the desktop as on Android. The names are now read from Adobe's ITC Zapf Dingbats Glyph List, in that font only.

### Added
- `FontList::covering_most`: the face with a glyph for the most of a set of characters.

### Changed
- `NOTICE` gives the licence of the ITC Zapf Dingbats Glyph List.

### Tests
- `kernkraft-pdf`: non-embedded `ZapfDingbats` and `Symbol` drawn by coverage; the face with more characters taken over an earlier one; a family of the list still taken first; a face with only a space of the font's characters refused; a character the chosen face lacks reported; a font that is not a symbol font left unchosen; the text of `ZapfDingbats` names.
- `kernkraft-font`: `covering_most` by count, by style among equals, and with no face to give.

### Results
- 3007 tests across 116 suites, all passed (276s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.3] - 2026-12-16 22:26 (IST)

The text corpus check no longer fails on two differences from poppler that were examined, so a new failure shows. Still alpha.

### Fixed
- **The text corpus check always failed** ([#54](https://github.com/verycareful/kernkraft/issues/54)), on six pages of two documents. They are now listed in `scripts/known-text-differences.tsv` with the counts each page gives and the reason. A listed page passes only while its counts are exactly those, and fails when one changes in either direction. A list that cannot be read ends the run, and an entry for a file not given to the run is printed. The last lines of the run say how many pages passed this way.

### Tests
- `scripts/test_compare_bbox.py`: a listed page with its counts, with a count off by one either way, with fewer differences than listed and with another page size; an entry for another file, for a page past the end and for a file not in the run; a list that cannot be read; the two command forms.

### Results
- 2996 tests across 116 suites, all passed (278s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.2] - 2026-12-16 21:40 (IST)

Symbols that were read as U+FFFD are read as characters, and an edit keeps the glyph each character was shown with. Still alpha.

### Added
- **More glyph names are read as text** ([#53](https://github.com/verycareful/kernkraft/issues/53)): XY-pic's arrow tips (`d0` to `d127`, in its eight tip fonts) as arrows, the symbols of LaTeX's `lasy` fonts, `circlecopyrt`, `triangleleftsld` and `trianglerightsld`, and FontAwesome's `exclamation-triangle`, `info-circle` and `pause-circle`. Search and copy give these characters where they gave U+FFFD. The arrow of a tip is the nearest of eight directions.

### Fixed
- **An edit could change which glyph showed a character it had not touched.** Where a font gives one character by several codes, such as the sizes of a TeX bracket, text set in that font took the first of them: a `\Big` parenthesis came back as the `\big` one. A character the block keeps is now shown by the code that showed it, a new one by the code the block already shows it with, and lines are broken by those widths.

### Changed
- `NOTICE`: the entry for the `pdfx` glyph names covers the `lasy` and arrow tip tables.

### Tests
- `kernkraft-pdf/tests/font/simple.rs`: the text of each new name; numbered names have no text under another font.
- `kernkraft-pdf/tests/edit_text/kept.rs`: kept and new characters in a font with several codes for one, a block that shows two of them, arrow tips, and line breaks by the kept widths.
- `kernkraft-pdf/src/edit_text/kept.rs`: the characters kept are a longest common subsequence.
- `kernkraft-pdf/src/font/glyphlist.rs`: the new tables are sorted and the extra names are in no other list.

### Results
- 2996 tests across 116 suites, all passed (304s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.1] - 2026-12-16 20:27 (IST)

A right-to-left character whose mirror image is only approximate is set, and the edit says so. Still alpha.

### Fixed
- **A right-to-left character with only a best-fit mirror image was refused** ([#52](https://github.com/verycareful/kernkraft/issues/52)): Hebrew text holding U+2209 could not be set. The 74 pairs that BidiMirroring.txt marks `[BEST FIT]` are now used beside the exact ones, as HarfBuzz uses them. The character is drawn with its pair's glyph, and search and copy give what was typed. A mirrored character with no pair is still `MirroredGlyphNotSet`.

### Changed
- **`Edited` and `TextAdded` have a new field, `approximate_mirrors`**: the typed characters that were drawn with an approximate image. The engine's answer to an edit or an added text names each one in `notes`.
- **A font needs the mirror's glyph for a best-fit character that is right to left**, and only there. Without it the edit is refused with `NoGlyphForCharacter`, or `FamilyLacksCharacter` for a family named, giving the mirror character.

### Tests
- `kernkraft-pdf/src/edit_text/arrange.rs`: a best fit drawn with the typed character; a character with no pair; which characters count as approximate, by direction and paragraph; which images a font needs.
- `kernkraft-pdf/tests/edit_text/bidi.rs`: a best fit set, read back and answered, in an edit and in added text; exact pairs and left-to-right characters not answered; a face without the image; a character with no pair; the shaper draws the table's image for every pair.
- `kernkraft-pdf-engine/src/edit.rs`: the note of each character.

### Results
- 2982 tests across 116 suites, all passed (285s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.11.0] - 2026-12-16 19:05 (IST)

New text is shaped: Arabic letters join, Indic syllables are formed and reordered, and marks sit on their letters. Still alpha.

### Added
- **Text set in a font of the list is shaped** ([#51](https://github.com/verycareful/kernkraft/issues/51)), by `harfrust`, the Rust port of HarfBuzz, with the face's own tables: joining forms, reordered syllables and conjuncts, mark positions, ligatures and kerning. Search and copy give the text as it was typed, through an `ActualText` wherever glyphs and characters do not correspond one for one. A block with letter spacing gets no optional ligature, and no letter spacing goes between joined letters.

### Changed
- **The block's own font is not used again for text that needs shaping** (a letter of a script a shaper handles, a combining mark, a conjoining Hangul jamo or a join control). A font of the list is embedded instead, and without a list the edit is `FontListRequired`.
- **A face with no glyph substitutions for a script that joins or forms syllables is not taken for its text.** When no other face can be, the edit is refused with `NoGlyphForCharacter`, or `FamilyLacksCharacter` for a family named, giving the first such letter.
- **Latin text in a font of the list is now kerned and has the font's ligatures**, so its widths and line breaks can differ from those of 0.2.10.2. Text set in the block's own font is placed as before.
- A join control (U+200C, U+200D) needs no glyph in the face.
- `kernkraft-pdf` depends on `harfrust` and `unicode-script`, which `resvg` already brings into the workspace.

### Fixed
- **New text that needs shaping was drawn wrong instead of refused** ([#51](https://github.com/verycareful/kernkraft/issues/51)): Arabic letters unjoined, Devanagari signs out of place, marks over or beside their letters.
- **Glyphs of one `ActualText` group could be lost to the text layer.** One set more than half an em above or below its line, or at the same place as another of the group, was dropped, so deleting or editing the block left it on the page. The glyphs after the first are now read on the first one's line.

### Tests
- `kernkraft-pdf/tests/edit_text/shaping.rs`: joining forms from the right; a kern pair; a ligature that reads as its letters; letter spacing against ligatures and against joined letters; a vowel sign set before its consonant; a mark far above the line, read, removed and edited again; text that needs shaping against a page font that has its codes; faces with no substitutions; lines broken by their shaped width; an empty line and text of no script; added text; a variable face at a bold instance. The faces are built by the tests, with `GSUB` and `GPOS` tables written by `tests/edit_text/layout_tables.rs`.
- `kernkraft-pdf/src/edit_text/shaping.rs`: which text needs shaping, which scripts need a face's rules, and the script of a character that has none of its own.

### Results
- 2972 tests across 116 suites, all passed (278s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.10.2] - 2026-12-16 11:05 (IST)

The lines of a double-spaced paragraph are one block, so an editor can open the paragraph and reflow it. Still alpha.

### Fixed
- **Each line of a double-spaced paragraph was a block of its own** ([#50](https://github.com/verycareful/kernkraft/issues/50)). Two lines were one block only when their baselines were at most 1.7 em apart, and `testdata/kern-sample.pdf` sets 10.5 pt text 19.9 pt apart (1.9 em): every line was a block and `TextBlock::wrapped_lines` was false everywhere. Lines further apart than 1.7 em are now one block when a neighbouring gap repeats theirs (within 0.1 em) and the upper line ran on into the lower one, that is, the next line's first word would not have fitted after it. Each paragraph of the sample is one block with its wrapped lines marked.

### Changed
- **A gap clearly larger than the spacing beside it ends a block.** A gap over 0.5 em more than the gap above or below it now separates two blocks even within 1.7 em. Section headings set this way are no longer part of the paragraph under them, and some stacked mathematics is read as more, smaller blocks.
- **Evenly spaced lines past 1.7 em that ran on are one block, whatever they are.** Single lines of about equal width, such as a column of page numbers on a contents page, can read as one block.

### Tests
- `kernkraft-pdf/tests/text/layout.rs`: single, 1.5 and double spacing; two lines alone beyond 1.7 em; gaps within and beyond the 0.1 em of one pitch; paragraphs set apart by extra room, at double spacing and at tight spacing; a gap under 0.5 em over the pitch; a short last line ending a double-spaced paragraph; evenly spaced contents entries and list items that stay apart; lines of one width at an even pitch, which read as one block; lines that do not overlap; each paragraph of `kern-sample.pdf`. The test of the reading order of three blocks now sets them at uneven gaps.
- `kernkraft-pdf/tests/text/bidi.rs`: a double-spaced right-to-left paragraph is one block; a short right-to-left line ends it.

### Results
- 2953 tests across 116 suites, all passed (270s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.10.1] - 2026-12-16 10:26 (IST)

A font a render or an edit reports is named by its own name as well as by the page's key for it. Still alpha.

### Fixed
- **Substituted and left-out fonts were named by their resource key (`F1`), not by the font's name** ([#49](https://github.com/verycareful/kernkraft/issues/49)). Every font a render or an edit reported carried the operand of `Tf`, which means nothing to a user and can be another font on the next page, though `FontSubstitution::name` was documented as the `BaseFont`. On `kern-sample.pdf` an edit of a Helvetica block answered the note `substitute font used for: F1 (DejaVu Sans)`; it now answers `substitute font used for: Helvetica (DejaVu Sans)`. A font with no `BaseFont` is named in the note by its resource name.

### Changed
- **`DiagnosticKind::FontSubstituted`, `FontUnavailable` and `GlyphMissing` carry `resource: Name` and `base_font: Option<String>`** where they carried `name: Name`. `base_font` is the `BaseFont` without its subset tag (ISO 32000-1, 9.6.4), `None` for a font with none. A caller that matches on `name` needs the new field names.
- **`FontSubstitution` and `LeftOut` carry the same two fields.** `FontSubstitution::name` is now `resource` and `base_font`. `LeftOut::font()` is replaced by `LeftOut::resource()` and `LeftOut::base_font()`, which answer for every kind.
- **The wire gives both names.** Each entry of the `left_out` answer of `render` is `{ "kind", "resource", "base_font" }`, with `base_font` `null` for a font with no `BaseFont`; the `font` key is gone. The `notes` of an edit stay strings and name the `BaseFont`, or the resource name when there is none.

### Added
- **`Font::postscript_name`** gives the `BaseFont` without its subset tag, which the font editor already used to find the face a font was made from.

### Tests
- `kernkraft-pdf/tests/raster/text.rs`: a render of `kern-sample.pdf` with no font list leaves out `F1` as `Helvetica-Bold` and `F2` as `Helvetica`; a font with no program leaves out by its `BaseFont`; a font with a subset tag is left out without the tag; a font with no `BaseFont` is left out with `None`; the diagnostics carry both names.
- `kernkraft-pdf/tests/edit_text/edit.rs`: an edit reports the block's `BaseFont` and its resource name; a subset tag is removed; a name that only looks like a tag (five capitals, or a lower-case letter in the tag) is kept whole; a font with no `BaseFont` reports `None`.
- `kernkraft-pdf-engine` (`edit::tests`): a note names the `BaseFont`, or the resource name when there is none. The engine, JNI and Tauri render tests expect `resource` and `base_font` on the wire, and the JNI edit test expects the whole note, `substitute font used for: Helvetica-Bold (Cyrillic Sans)`.

### Results
- 2937 tests across 116 suites, all passed (270s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.10.0] - 2026-12-16 10:09 (IST)

A new kind of left-out content no longer breaks a caller without a compile error. Still alpha.

### Added
- **`LeftOut::code` and `LeftOut::font`** ([#48](https://github.com/verycareful/kernkraft/issues/48)). `code()` gives the kind's wire name (`font_unavailable`, `glyph_missing`) and `font()` the font it belongs to, or `None` for a kind that has none. Both are exhaustive matches inside `kernkraft-pdf`, so a new kind of left-out content does not compile until its code is written. `kernkraft-pdf-engine` calls them in place of its own `match`. The `left_out` answer of `render` is unchanged.

### Changed
- **`LeftOut` is `#[non_exhaustive]`.** A `match` on it outside `kernkraft-pdf` needs a wildcard arm, so a later kind of left-out content (a shading, a pattern, a soft mask or an image a render leaves out) is not a breaking change for callers.

### Tests
- `kernkraft-pdf` (`render::tests`): each kind's `code()` and `font()`. The existing raster and engine render tests pass unchanged with the same wire names.

### Results
- 2929 tests across 116 suites, all passed (272s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.9.17] - 2026-12-16 09:50 (IST)

A family named for new text is honoured or the edit is refused. Still alpha.

### Fixed
- **A family named in an edit was replaced by another face when it lacked a character, with no note** ([#47](https://github.com/verycareful/kernkraft/issues/47)). `TextStyle::with_family("X")` put X first in the search, but the search went on past it: when no face of X had every character of the new text, or X was not in the font list at all, the text was set in the block's kind of family, then another text family, then any face that covered it, and no `FontSubstituted` was raised because a family had been named. `editText` with the family `Oxanium` and the text `日本` set the text in Noto Sans CJK JP and said nothing. Now a named family is looked at alone: the closest in style of its faces that has every character sets the text, and when the list has no face of it, or none with every character, `edit_text` and `add_text` return the new `PdfError::FamilyLacksCharacter { family, character }` and write nothing. `character` is the first character the family lacks (one that no face of the family has, else one the closest face lacks) and `None` when the list has no face of the family. With no family named, the fallback and its `FontSubstituted` note are as before. The application decides what follows, for example to offer the text in a face that has the characters by retrying with no family.
- **A new error variant on the wire.** `kernkraft-pdf-engine` reports it with the `kind` `FamilyLacksCharacter` for `editText` and `addText`. `PdfError` is not `non_exhaustive`, so a `match` on it outside this workspace needs an arm for the new variant.

### Tests
- `kernkraft-pdf/tests/edit_text/face.rs`: with a Latin-only family and a Japanese face in the list, `edit_text` and `add_text` naming the Latin family for Japanese text are refused with the family and the first character it lacks; the refusal names the first character the family lacks in a text it partly has; a character no face of a two-face family has is named before one that another face has; the Japanese face is not used in place of the named family; a family the list does not have is refused with no character; a named family that has every character sets the text with no `FontSubstituted`; with no family named the same Japanese text is set in the Japanese face and reported.
- `kernkraft-pdf-engine/tests/edit.rs`: the refusal reaches the wire as `FamilyLacksCharacter` for `editText` and `addText`, with the family and the character in the message, the block unchanged afterwards, and no character in the message for a family the list lacks.
- `kernkraft-pdf/tests/edit_text/edit.rs`: the test of a character the named family lacks now expects `FamilyLacksCharacter`, where the character was refused as `NoGlyphForCharacter`.

### Results
- 2927 tests across 116 suites, all passed (270s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.9.16] - 2026-12-15 18:26 (IST)

A subscript set under the underline of its base reads as part of the base's line. Still alpha.

### Fixed
- **A subscript under underlined text was read as a line of its own** ([#46](https://github.com/verycareful/kernkraft/issues/46)). The text layer parts a smaller cluster from a larger one when a thin rule lies between them, which is how a numerator is kept apart from what is below its bar. An underline drawn under a word has the same shape, so `H` underlined with a `2` below the underline came out as the lines `H` and `2`. A rule that runs under the whole of the larger cluster, beyond the smaller one, and lies below it, is now read as its underline and parts nothing, so the text reads `H2`. A rule above the larger cluster still parts the two, so a numerator over a denominator that the bar spans is still its own line. An underline that stops short of the base's start or end is not recognised as one.

### Tests
- `kernkraft-pdf/tests/text/layout.rs`: a subscript under a rule that runs under the whole word and the subscript stays one line (`Hello2`); a rule that starts inside the word parts the subscript; a bar over a denominator, spanning all of it, still parts the numerator above it.

### Results
- 2917 tests across 116 suites, all passed (272s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.15] - 2026-12-15 17:52 (IST)

The open major dependency bumps are taken, each tried alone against the full gate. Still alpha.

### Changed
- **Major dependency bumps** ([#43](https://github.com/verycareful/kernkraft/issues/43)). aes 0.9.4 and flate2 1.1.11; base64 0.23; sha2 0.11 together with md-5 0.11 (they share `digest` 0.11); getrandom 0.4; moxcms 0.9; resvg 0.50; jiff 1; skrifa 0.50 with read-fonts 0.47; jni 0.22. zbus stays on 5, because zbus 6 always depends on socket2, which `deny.toml` bans.
- **Code ported to the new APIs.** `kernkraft-font` reads the CFF charset lookups that now return `Option` and the renamed error variants of skrifa 0.50 and read-fonts 0.47. `kernkraft-fs` uses jiff's `ZonedDateTime` (the trash `DeletionDate`). `kernkraft-jni` uses jni 0.22's `Env` and `EnvUnowned`; every export keeps its symbol name and arguments, so callers need no change.
- **Rendering is unchanged by the colour and font bumps.** The first page of 43 test PDFs draws byte for byte the same with moxcms 0.9 and with skrifa 0.50 as before, and three PDFs with ICC colour spaces draw the same with moxcms 0.9. With resvg 0.50, 199 of 200 sampled SVG icons thumbnail identically; one icon with Gaussian-blur shadows differs in 151 of its 4096 pixels, all in the shadows.

### Fixed
- **A JNI export could fail without telling Kotlin.** A reply string the JVM could not allocate returned null with nothing thrown. It now throws a `RuntimeException` unless the JVM already has an exception pending. A panic outside the engine's own panic net now throws a `RuntimeException` too, where it would have unwound into the JVM.

### Tests
- `kernkraft-fs`: `put_writes_the_local_time_it_ran_at` parses the `DeletionDate` that `Trash::put` writes with `%Y-%m-%dT%H:%M:%S` and checks it lies between the local time read before the call and the local time read after it. The existing test checked only its length and the `T`.

### Results
- 2914 tests across 116 suites, all passed (267s, CachyOS Linux x86-64, rustc 1.99.1).

## [0.2.9.14] - 2026-12-15 16:45 (IST)

The theme reader knows every key hyprtoolkit 0.8.0 reads from `hyprtoolkit.conf`. Still alpha.

### Fixed
- **hyprtoolkit's font sizes and icon theme were listed as ignored keys** ([#42](https://github.com/verycareful/kernkraft/issues/42)). `h1_size`, `h2_size`, `h3_size`, `font_size`, `small_font_size` and `icon_theme` are valid keys, and a file that set them had those lines in `HyprToolkit::ignored` as if they were mistakes. `HyprToolkit` now has a field for each. A size that is not a non-negative integer is still listed as ignored; an empty `icon_theme` is unset, as in hyprtoolkit, where it means the first theme found. No design token is taken from the new fields.

### Tests
- `kernkraft-theme/tests/parse.rs`: a file with all six keys gives each its value and lists nothing as ignored; for each size, `-1`, `big`, `11.5` and an empty value are listed as ignored; an empty `icon_theme` is unset and not ignored, also after a line that set it.

### Results
- 2913 tests across 116 suites, all passed (280s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.13] - 2026-12-15 16:28 (IST)

Saves that would lose a file's owner or attributes, copies to vfat, and `same_filesystem` on overlayfs and FUSE are tested ([#41](https://github.com/verycareful/kernkraft/issues/41)). No library code changes. Still alpha.

### Changed
- `same_filesystem`'s documentation says what overlayfs and FUSE do. On both, folders of one mount are called the same and a rename between them can still be refused with `EXDEV`: overlayfs refuses a folder that is in a lower layer unless it is mounted with `redirect_dir=on`, and a FUSE server may refuse any item. `move_items` then copies the item and deletes the source. The opposite wrong answer, "different" for a rename that would work, does not happen within one overlayfs or FUSE mount.
- CI has a job for the `kernkraft-fs` tests that need root. Only the test binary runs under `sudo`, and each test drops back to the plain user for the code it checks.

### Tests
- `kernkraft-fs/tests/privileged.rs` (ignored by default, they need root): a save over a file of another user, or over the user's own file in a group the user is not in, fails with `OwnershipNotKept`; a save that would lose `security.capability` fails with `XattrsNotKept`; each leaves the file and its folder as they were. A copy of a file and a folder with extended attributes to a vfat image finishes, with one `XattrsNotKept` warning for each, naming its attributes.
- `kernkraft-fs/tests/same_filesystem_layered.rs`: on overlayfs a file of the lower layer and a new folder are renamed, and a folder of the lower layer is refused with `EXDEV` and moved by `move_items` as a copy; on a FUSE filesystem served by the test, one file is renamed and one is refused by the server. `same_filesystem` says "same" for all of them.

### Results
- 2910 tests across 116 suites, all passed (279s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.12] - 2026-12-15 16:05 (IST)

All folder watches share one inotify instance, so the number of open folders is no longer bound by the per-user instance limit. Still alpha.

### Fixed
- **Every folder watch opened its own inotify instance** ([#40](https://github.com/verycareful/kernkraft/issues/40)). inotify instances are limited per user (`/proc/sys/fs/inotify/max_user_instances`, 128 by default), and every other program the user runs counts against the same limit. With many folder tabs or windows open, `watch_dir` failed with `Too many open files` and the view of that folder did not update. One instance and one thread now serve every watch; they start with the first watch and end with the last. Two keys on one folder share its inotify watch, and each still gets its own events, debounced on its own, with renames under the path it was given. A key that joins a folder already watched is not told of what happened there before it came. When the kernel's event queue overflows, every key gets a `dir-changed`, since the lost events may have been any folder's.

### Tests
- `kernkraft-tauri/tests/watch.rs`: one folder more than the instance limit is watched, and each gets its change; two keys on one folder both get its changes, and one goes on after the other is unwatched; a key watching the same folder again gets one event; a deleted folder is gone for both of its keys while another folder stays watched; a folder moved and then watched at its new path is gone only for the old key; a rename from before a key joined is not its change; a folder watched through a symbolic link reports renames under the link.
- `kernkraft-tauri/src/watch.rs`: a queue overflow is a change for every key; a failed instance ends every key with the error, and the next watch starts a new one; the inotify watch goes with its last key; closing one of two windows on a folder leaves the other's watch; a listener may end the watch it is told of.

### Results
- 2908 tests across 114 suites, all passed (278s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.11] - 2026-12-15 15:44 (IST)

The labels of undo and redo are answered at once while a file operation holds the journal. Still alpha.

### Fixed
- **`undo_state` waited for a running undo or a stuck rename** ([#39](https://github.com/verycareful/kernkraft/issues/39)). It read the labels of the next undo and redo under the lock of the undo journal, which an undo or redo holds for its whole run (minutes, when a large tree moves back across filesystems) and a rename or create holds while its system call is stuck on a hung mount. An Edit menu that asks for its labels stalled with it. The labels are now kept beside the journal under a lock of their own, held only to read or replace them, and every change of the journal publishes the new ones before the journal is released, also when an undo fails and takes its entry off. While an undo, a redo, a rename or a create runs, `undo_state` answers with the labels from before it started.

### Tests
- `kernkraft-tauri/src/ops.rs`: with an undo held in the middle of its run, `undo_state` answers with the labels from before it, and with the new ones once it has ended; with the journal held as a stuck create holds it, `undo_state` still answers.
- `kernkraft-tauri/tests/ops.rs`: the labels after a copy, a move, a trash, undos, a redo, a create that clears the redo, an undo refused for a changed item, a delete, an undo refused as irreversible, and a create that fails.

### Results
- 2895 tests across 114 suites, all passed (274s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.10] - 2026-12-13 19:08 (IST)

Removing an annotation or pages no longer writes `Limits` on the root of a tree. Still alpha.

### Added
- `testdata/tagged.pdf`, a tagged page of our own: a heading, paragraphs, a figure with `Alt`, a link annotation that the structure tree names by an `OBJR`, and a side note that only the tags put last. `scripts/make-tagged-fixture.py` writes it, and the file names its licence in its comment lines.

### Fixed
- **Removing an annotation, or pages, wrote `Limits` on the root of a number or name tree** ([#38](https://github.com/verycareful/kernkraft/issues/38)). ISO 32000-1 (Table 37) gives `Limits` to the nodes below the root only. A root held in an object of its own, as most files have it, was given one whenever the tree was filtered: the structure tree's `ParentTree` and `IDTree`, and the named destinations. So removing any annotation from a tagged file wrote its parent tree again, even when the tree did not name that annotation. A root now gets no `Limits`, and a tree that loses nothing stays as the file has it.

### Tests
- `kernkraft-pdf/tests/annot/tagged.rs`: on `testdata/tagged.pdf` the blocks are read in the order of the tags; adding, changing and removing an annotation of each kind, and changing the tagged link, leave every object of the structure tree as the bytes the file had, and leave the text, block places and reading order a new `TextExtractor` reads; removing the tagged link takes its `OBJR` out of its element and its key out of the parent tree, and writes no other object of the tree.
- `kernkraft-pdf/tests/pages/remove.rs`: after a page is removed, a parent tree with a child node has `Limits` on the child and none on its root.
- `kernkraft-pdf/tests/edit_text/main.rs`: the checks that run on every PDF of `testdata/` include the tagged page.

### Results
- 2892 tests across 114 suites, all passed (292s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.9] - 2026-12-13 13:41 (IST)

Reading a page's text and fonts runs the page once, not once a block. Still alpha.

### Added
- `Document::text_blocks_editability` answers `text_block_editability` for every block of a page, and `block_styles` answers `block_style`, each from one run of the page's content.

### Fixed
- **`text`, `pageFonts` and `addText` interpret the page once, not once for each block** ([#37](https://github.com/verycareful/kernkraft/issues/37)). Whether a block can be edited, and the style it gives new text, were each found by running the page's whole content stream to collect that block's showing operations, so a page of N blocks was interpreted N times. The page is now run once for all the blocks asked about, keeping every showing operation they need, and each block is checked against that run with the same rules as before. `text` and `pageFonts` ask once for the whole page, and `addText` runs the page once to find the nearest block it can follow. On ISO 32000-1's own PDF (756 pages, 27172 blocks, release build), `text` on a page whose text is already read falls from 30.0 ms to 3.0 ms a page on average (worst 171 ms to 17 ms), and `pageFonts` from 30.7 ms to 4.2 ms.

### Tests
- `kernkraft-pdf/tests/edit_text/editability.rs`: one page with plain text, text in a clipping render mode and text of size 0 answers each block for itself; no blocks give no answers; blocks of another snapshot are not on the page; on every page of every PDF in `testdata/`, one run gives each block the answer it gets alone.
- `kernkraft-pdf/tests/edit_text/add.rs`: Courier at 10, Helvetica at 20 and invisible text each give their own style, or none; on every page of every PDF in `testdata/`, one run gives each block the style it gets alone.

### Results
- 2886 tests across 114 suites, all passed (278s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.8] - 2026-12-13 13:25 (IST)

Fills thinner than a quarter pixel are drawn. Still alpha.

### Fixed
- **A fill thinner than a quarter pixel gets its ink** ([#36](https://github.com/verycareful/kernkraft/issues/36)). Fills were anti-aliased by `tiny-skia`, which samples four rows a pixel, so a shape thinner than a quarter pixel could lie between two rows and get no ink: the bar of an `e` in 9 pt text drawn at one pixel a point, or a thin filled rule, vanished at some positions. Every fill, clip and shading bounding box now takes its coverage from an exact area rasteriser: the path is flattened in device space, each line adds the signed area it covers to the pixels of each row it crosses, and a running sum along the row gives the nonzero or even-odd coverage (ISO 32000-1, 8.5.3.3). A pixel's coverage is the area of the shape inside it, however thin the shape; where edges of several contours meet inside one pixel, the area-weighted winding number stands for it. The brush is painted through that coverage, times the clip and the soft mask, as shape scales the source in 11.3. Curves are cut to the state's flatness tolerance (10.6.2, the `i` operator and `FL`), never coarser than 1/8 device pixel, and a flatness of 0 is that default (Table 57). Strokes are unchanged.

### Tests
- `kernkraft-pdf/src/render/coverage.rs`: a rectangle 0.2 pixel wide at 20 offsets across a pixel, both ways round, always gets ink and its area within rounding; a unit square on whole pixels covers one pixel and no other, half a pixel off a quarter of four; the centre of a self-overlapping star is inside for nonzero and a hole for even-odd; an open subpath is closed; a shape past the left edge covers what is inside; a circle covers its area within the tolerance; a shape outside the target covers nothing; the tolerance is the flatness, at most the device's.
- `kernkraft-pdf/tests/raster/paths.rs`: a fill 0.2 pixel thick, upright and across, gets 51 of 255 of ink at each of 20 offsets; a clip 0.2 pixel wide lets its share through; a square half a pixel off draws a quarter grey on four pixels.

### Results
- 2880 tests across 114 suites, all passed (286s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.7] - 2026-12-13 13:02 (IST)

A font that is not embedded is drawn at the PDF's widths, weight and slant. Still alpha.

### Fixed
- **A substituted font is fitted to the widths, weight and slant of the font it stands in for** ([#35](https://github.com/verycareful/kernkraft/issues/35)). A font with no program was drawn with the list's face as it was: its own advances, so a wider or narrower face overlapped or left gaps between glyphs placed at the PDF's widths, and upright and light when the list had no bold or italic face of the family. Each glyph of the face is now scaled horizontally to the width the PDF states for it (`Widths`, the standard 14 metrics, or a horizontal CIDFont's `W` and `DW`; a code left to `MissingWidth` keeps the face's width). A face lighter than a bold font is emboldened until its vertical stems are as wide as the font's `StemV` (ISO 32000-1, Table 122), or the standard font's `StdVW` when the font has no descriptor, after that scaling; the face's own stem is measured on its `l`, `I` or `|`, and nothing is added when it is already as wide. An upright face for an italic font is slanted by its `ItalicAngle`, from the descriptor or the standard metrics. The outline itself is changed, so filling, stroking and clipping text use the same shape. Strokes are emboldened by the same amount in every direction; no stem is added when neither `StemV` nor `StdVW` is known or the face has no glyph to measure, and no slant when the angle is 0.

### Changed
- The standard 14 metrics carry each font's `ItalicAngle` and `StdVW`, from Adobe's AFM files and Adobe's 1997 Core 14 AFM files.

### Tests
- `kernkraft-pdf/src/render/fit.rs`: emboldening grows a square by half the amount on each side whichever way its contour runs, shrinks the counter of a ring, moves a contour's start once when a line closes it, keeps a point past the miter limit to half the amount, and leaves the outline alone for nothing to add.
- `kernkraft-pdf/tests/raster/fit.rs`: a regular face for a bold font with `StemV` 300 against its stem of 100 draws a stem a point wider on each side, and none when `StemV` is no wider; an upright face for an `ItalicAngle` of -45 leans 6 points over 6 rows; `Helvetica-BoldOblique` with no descriptor draws heavier and slanted where `Helvetica` from the same face does neither; `Widths` twice the face's advance draw each `A` twice as wide with white between them; a font with no `Widths` keeps the face's width.
- `kernkraft-pdf/tests/raster/text.rs`: the bold instance of a variable face is chosen and drawn at the standard widths of `Helvetica` and `Helvetica-Bold`.

### Results
- 2868 tests across 114 suites, all passed (283s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.6] - 2026-12-13 12:40 (IST)

Tagged text in a form XObject can be edited. Still alpha.

### Fixed
- **Text in a form under marked content with an `MCID` can be edited** ([#34](https://github.com/verycareful/kernkraft/issues/34)). Such a block was refused with `EditBlocker::TaggedFormContent`, because an edit writes the text into a copy of the form and the structure tree names the form's content by the form object (ISO 32000-1, 14.7.4.2, `Stm`). An edit or deletion now points every marked-content reference of the edited page to a copied form at its copy: an indirect `MCR` is written again, and a direct one is rewritten in the object that holds it. References on other pages keep the form, which those pages still invoke, and the copy keeps `StructParents`, so the edited text stays in its structure element and its place in the reading order. `TaggedFormContent` now means only the cases where the references cannot be told apart: the page invokes the form more than once, a reference to it names no page, or the structure tree root is written directly in the catalogue.

### Tests
- `kernkraft-pdf/tests/edit_text/tagged.rs`: one tagged form drawn on two pages. Editing it on page 1 points the indirect reference of page 1 at the copy and leaves the direct reference of page 2 on the form; editing on page 2 rewrites the element holding the direct reference and keeps its other entries; a deletion retargets too. The copy keeps `StructParents`, and a new `TextExtractor` reads the edited text in the order the tree gives, which differs from the page's order. A form drawn twice on the edited page, and a reference naming no page, are refused; a form drawn twice on another page is not.
- `kernkraft-pdf/tests/edit_text/edit.rs`: tagged text in a form that no structure tree names is editable.

### Results
- 2857 tests across 114 suites, all passed (282s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.5] - 2026-12-13 12:25 (IST)

The Tauri plugin answers with the fonts of a PDF page. Still alpha.

### Fixed
- **`kernkraft-tauri` has a `pdf_page_fonts` command** ([#33](https://github.com/verycareful/kernkraft/issues/33)). The plugin took the `addText` edit through `pdf_apply` but had no command for the read that goes with it, so only the JNI adapter could offer a font for added text. `pdf_page_fonts(handle, page, near?, job?)` answers with the engine's `page_fonts`: the fonts of the page's text, each with its size, colour, blocks and character count, most used first, and with `near` (a point of the displayed page) the entry of the block new text added there would follow marked `nearest`. It takes a `job` like the other long PDF commands, and `allow-pdf-page-fonts` is in the default permission set.

### Tests
- `kernkraft-tauri/tests/pdf.rs`: on `testdata/kern-sample.pdf`, the heading's font (Helvetica-Bold, 24 points, black, not embedded) is listed and marked `nearest` for a point inside it, with the body's Helvetica at 11 points listed too, most used first; without a point no entry is marked and `nearest` is null; an unknown handle is refused as `pdf_links` refuses it.
- `kernkraft-tauri/tests/acl.rs`: the default permission set allows `pdf_page_fonts`.

### Results
- 2849 tests across 114 suites, all passed (276s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.4] - 2026-12-13 01:15 (IST)

An append with no edit since the last one writes nothing. Still alpha.

### Fixed
- **`EditSession::append_since` writes nothing when nothing changed since the last append** ([#32](https://github.com/verycareful/kernkraft/issues/32)). Called with a length an earlier append returned, and with no edit since, it returned an update whose only change was a new `ModDate`, so every such call added another update to the file. The documentation says nothing is written when there is nothing to append, and that held only from the file as opened. Each append is now compared with the document it was made from, which carries no `ModDate` of its own, and the same document gives empty bytes and the same length. An undo back to the appended document gives the same; an undo past it still appends the update that restores the earlier document.

### Tests
- `kernkraft-pdf/tests/session/append.rs`: with no edit after an append, the next `append_since` from its length returns no bytes and the same length; the same after an edit and its undo; an undo past the appended document returns an update that restores the file's own content.

### Results
- 2845 tests across 114 suites, all passed (275s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.3] - 2026-12-13 01:03 (IST)

`open_url` opens `http`, `mailto` and `tel` links as well as `https`, with the same cleaned environment. Still alpha.

### Fixed
- **`open_url` takes the links a document carries, not only `https`** ([#30](https://github.com/verycareful/kernkraft/issues/30)). An application that had to open an `http:`, `mailto:` or `tel:` link went through another opener, which started the browser or mail client with the application's whole environment: an AppImage's own variables and the variables the application set for itself reached it. `open_url` now takes `https`, `http`, `mailto` and `tel` URLs. The scheme is read by the grammar of RFC 3986 section 3.1 and must be one of the four in lower case. Every character must be in RFC 3986's reserved and unreserved sets or a percent-encoding (section 2). An `http` or `https` URL needs a host (RFC 9110 sections 4.2.1 and 4.2.2). A `tel` URL needs a number before any parameter (RFC 3966 section 3), and a `mailto` URL may have no recipient (RFC 6068 section 2). Anything else is `InvalidArgument` and nothing is started. The URL is handed on as given to the default application for `x-scheme-handler/<scheme>`, started through `kernkraft-xdg-apps` so the bundle's and the application's own variables are removed. When no default is set for the scheme, the error is `NoUrlHandler` naming it.

### Tests
- `kernkraft-tauri/tests/apps.rs`: each of the four schemes starts its own handler with the URL unchanged, including `mailto:` with no recipient and a local `tel` number with a `phone-context`; `file:`, `javascript:`, `ftp:`, a URL with no scheme or an empty one, an upper-case scheme, an `http` URL with no authority or no host, a space in a `mailto` URL, and a `tel` URL with no number are refused and start nothing; a `tel` or `mailto` URL with no default answers `NoUrlHandler` naming its scheme.
- `kernkraft-tauri/tests/open_url_env.rs`: the handler started for a `mailto` link inside a bundle gets no `APPDIR`, no bundle `PYTHONHOME` and none of the application's own variables, and keeps the user's.

### Results
- 2842 tests across 114 suites, all passed (274s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.2] - 2026-12-13 00:35 (IST)

A program started from an AppImage build no longer inherits the bundle's forced `GTK_THEME`. Still alpha.

### Fixed
- **A program started from an AppImage keeps the user's GTK theme** ([#29](https://github.com/verycareful/kernkraft/issues/29)). The AppImage's GTK hook (from linuxdeploy-plugin-gtk) sets `GTK_THEME` to `Adwaita:dark` or `Adwaita:light`, whatever the user had, and every GTK program started from the application inherited it. Inside a bundle (`APPDIR` set), a started program now gets the `GTK_THEME` from before the bundle when a launcher outside it recorded one: `KERNKRAFT_OUTER_GTK_THEME` holds the value, or `KERNKRAFT_OUTER_GTK_THEME_UNSET` says there was none (a recorded value wins when both are set). With no record, a `GTK_THEME` that is exactly `Adwaita:dark` or `Adwaita:light` while `APPIMAGE_GTK_THEME` is unset is removed, since only the hook sets it that way; any other value is kept. Outside a bundle `GTK_THEME` is not touched. Both record variables are removed from every started program.

### Tests
- `kernkraft-xdg-apps/src/bundle_env.rs`: a recorded value is restored, an empty one too; a record of unset removes `GTK_THEME`; a recorded value wins over a record of unset; with no record, `Adwaita:dark` and `Adwaita:light` are removed in a bundle, kept when `APPIMAGE_GTK_THEME` is set, and any other value (`Adwaita`, `adwaita:dark`) is kept; outside a bundle `GTK_THEME` is untouched and both records are removed; the removal of the application's own variable wins over a restored `GTK_THEME`.

### Results
- 2840 tests across 113 suites, all passed (273s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.1] - 2026-12-13 00:25 (IST)

A program that fails as soon as it is launched is reported, with what it wrote to standard error. Still alpha.

### Fixed
- **A launched program that fails at once is reported** ([#28](https://github.com/verycareful/kernkraft/issues/28)). A program started from a desktop entry, a default application or a terminal had its standard error sent to `/dev/null`, and its exit status was thrown away when it was reaped. So a bad `Exec` line, a missing library or a crash on start counted as launched, and the reason was lost. Standard error now goes to a pipe that the reap thread reads for as long as the program, or any child it leaves holding the pipe, keeps it open, so a long-running program never blocks on a full pipe or gets `SIGPIPE`. A non-zero exit, or death by a signal, within `LAUNCH_FAILURE_WINDOW` (3 s) of the start is passed to a report callback with the program's ID, its status and the first `LAUNCH_STDERR_KEPT` (8 KiB) of its standard error as lossy UTF-8. A clean exit, or any exit after the window, is not reported, since launchers such as `flatpak run` and single-instance applications hand off and exit. For a `Terminal=true` entry the report is for the terminal emulator.
- A program that cannot be watched (no pidfd, Linux 5.3, or no thread to reap it) is killed and reaped, and the launch fails with `AppsError::Launch`.

### Added
- `kernkraft_xdg_apps::LaunchFailure`, `LaunchReport` (`Arc<dyn Fn(LaunchFailure) + Send + Sync>`), `LAUNCH_FAILURE_WINDOW` and `LAUNCH_STDERR_KEPT`.
- `kernkraft_tauri::EVENT_LAUNCH_FAILED` (`kernkraft://launch-failed`) with `LaunchFailed` (`{id, code, signal, stderr}`, exactly one of `code` and `signal` set), emitted for a program started by `launch_app`, `open_default`, `open_url` or `open_terminal`.

### Changed
- `launch`, `launch_in_terminal`, `launch_groups`, `open_default` and `open_terminal` in `kernkraft-xdg-apps` take a `&LaunchReport` as their last argument.

### Tests
- `kernkraft-xdg-apps/tests/launch.rs`: a program that writes `boom` and exits 3 is reported with status 3 and `boom`; a clean exit is not reported; a failure after the window is not reported; a program that writes 1 MiB to standard error is not blocked or killed, and its report keeps the first 8 KiB; a program killed by `SIGTERM` at once reports the signal; a child left holding the pipe does not delay the report; a `Terminal=true` entry reports for the terminal emulator under the entry's ID; `open_terminal` reports under `terminal`. The two existing launch tests check that nothing is reported.
- `kernkraft-tauri/tests/apps.rs`: a launched application that fails at once gives `kernkraft://launch-failed` with its ID, code and standard error.

### Results
- 2831 tests across 113 suites, all passed (272s, CachyOS x86-64, rustc 1.99.1).

## [0.2.9.0] - 2026-12-13 00:04 (IST)

A folder watch says which files were renamed in the folder, so an application can follow a file another program renamed. Still alpha.

### Added
- **A folder watch reports the renames inside the folder** ([#27](https://github.com/verycareful/kernkraft/issues/27)). `kernkraft://dir-changed` carried only the watch key, so a file renamed by another program looked like a file deleted and another created: Kern Desktop showed an open document as deleted. `DirEvent::renamed` now lists each rename since the previous event as `(from, to)`, in the order they happened, paired by the inotify cookie of its two events. A name renamed twice in one burst gives both pairs. A move out of the folder or into it is a plain change, as before. Both fields are left out of the JSON when empty, so an event with no rename is unchanged.
- `DirEvent::renamed_overflow` and `kernkraft_tauri::MAX_RENAMES` (4096): an event lists at most that many pairs and sets `renamed_overflow` when more renames happened, so a mass rename cannot grow the event without bound.

### Changed
- `DirEvent` has two new fields; a construction of it that names every field needs them.

### Tests
- `kernkraft-tauri/tests/watch.rs`: a rename in the watched folder gives one event with its pair; a move out of the folder and a move into it give events with no pair; a chain `a -> b -> c` in one burst gives both pairs in order; 4097 renames in one burst give the first 4096 pairs, in order, and `renamed_overflow`.
- `kernkraft-tauri/src/watch.rs`: a rename whose two events fall in two reads is paired; a `MOVED_FROM` still unpaired after the next read is dropped; a `MOVED_TO` with an unknown cookie is not a rename; a `MOVED_FROM` waiting at the end of a burst is paired in the next one; the cap sets the overflow, and taking the pairs clears it.

### Results
- 2822 tests across 113 suites, all passed (270s, CachyOS x86-64, rustc 1.99.1).

## [0.2.8.0] - 2026-12-12 23:38 (IST)

A new file can be written from bytes an application already holds, under the next free name. Still alpha.

### Added
- **Write given bytes into a new file under a free name** ([#23](https://github.com/verycareful/kernkraft/issues/23)). `kernkraft_fs::create_file_with(parent, stem, ext, bytes)` writes `stem.ext` in `parent`, or `stem (2).ext`, `stem (3).ext` ... when that name is taken, and returns the path written. Nothing is ever replaced or truncated: anything at a name, a dangling symlink or a folder included, makes it taken. The bytes are written once to a temporary file in the folder, synced, and renamed to the first free name by a rename that refuses to replace, so a partly written file never appears under any of the names and a failure leaves the folder as it was. A file manager can paste a picture copied to the clipboard this way.
- `kernkraft_tauri::Kernkraft::create_file_with`, the same for the application's own Rust code: refused with `Busy` while a file operation, an undo or a redo runs, and recorded for undo as a created file, which an undo moves to the Trash. It is not an IPC command, so the bytes never pass through the webview.

### Tests
- `kernkraft-fs/tests/ops_basic.rs`: the bytes are written under `stem.ext`; with `stem.ext` and `stem (2).ext` present, `stem (3).ext` is written and both are left as they were; a dangling symlink and a folder count as taken; a dotted extension is numbered as `a (2).tar.gz`; a folder that cannot be written leaves nothing behind, no temporary file included; a `/`, a NUL or an empty part is refused.
- `kernkraft-tauri/tests/ops.rs`: the call takes a free name, its undo moves the file to the Trash and its redo brings it back; the unit tests of the edits refused while an operation or an undo runs cover it.

### Results
- 2813 tests across 113 suites, all passed (270s, CachyOS x86-64, rustc 1.99.1).

## [0.2.7.4] - 2026-12-12 23:20 (IST)

An undo or redo of a move or rename says where each item was, so an application can follow it. Still alpha.

### Added
- `kernkraft_fs::UndoOutcome::moved`: each move or rename an undo or redo made, as `(before, after)` in the order they ran. A folder is one pair; trashes and restores are not listed.
- `kernkraft_tauri::WireMove` (`{from, to}`), and `moved` in the answer of `undo` and `redo` and in `WireDetails::Partial`.

### Changed
- `FsError::Partial` carries `moved`, the moves and renames of the items done before the undo or redo stopped. A pattern or a construction of `Partial` that names every field needs the new one.
- CI runs for a push to `main` and for a pull request, once each: no longer for a tag, whose commit `main` has already run, nor for the push of a pull request's own branch.
- A release is published only for the newest version tag. Of several tags pushed together, the older ones publish nothing, and the newest one's notes are every CHANGELOG section since the previous published release. GitHub starts no run when more than three tags are pushed at once; dispatching the release workflow with the newest tag publishes that case.

### Fixed
- **An undo or redo of a move or rename says where each item was** ([#26](https://github.com/verycareful/kernkraft/issues/26)). `UndoOutcome` listed each item only by its path afterwards, so an application holding something by path (an open document, a selection, a pin) could not follow the item: Kern Desktop left an open document's tab on a path that no longer held the file. The same holds for an undo that stops partway, which now names the items it did move.
- A test of the volume watcher failed when the machine running it mounted or unmounted anything during its quiet window (seen once on CI). It now watches the mount table of a sandbox with a private mount namespace, which nothing outside the test can change.

### Tests
- `kernkraft-fs/tests/undo.rs`: the undo of a rename lists `(new, old)` and its redo `(old, new)`; the undo of a move of a file and a folder lists two pairs, the folder once; the undo of a trash, of a create and the redo of a copy list nothing; an undo stopped by an error lists only the item it moved back; a redo of a move stopped by a cancel lists only the item it moved.
- `kernkraft-tauri/tests/ipc.rs`: `undo` and `redo` of a rename answer `moved` with the pair in each direction; `wire.rs`: the pairs of a `Partial` reach the wire, a path that is not UTF-8 included.
- `scripts/test_changelog_section.py`: the notes of a range of versions, compared by number, with `[Unreleased]` and versions with no section left out; CI now runs these tests.

### Results
- 2806 tests across 113 suites, all passed (267s, CachyOS x86-64, rustc 1.99.1).

## [0.2.7.3] - 2026-12-12 22:39 (IST)

A PDF whose free list is headed by generation 65536 keeps its cross-reference and stays editable. Still alpha.

### Added
- `kernkraft_pdf::DiagnosticKind::FreeGenerationOutOfRange`: a free cross-reference entry whose generation is past 65535. Raised once for a section, at the entry in a table and at the stream's object for a cross-reference stream.

### Fixed
- **A free cross-reference entry with a generation past 65535 no longer throws the whole table away** ([#24](https://github.com/verycareful/kernkraft/issues/24)). Some writers give object 0 generation 65536 where ISO 32000-1:2008, 7.5.4 gives 65535. kernkraft rejected the table, rebuilt the cross-reference and opened the file for reading only, though every offset in the table was right. A free entry's generation past 65535 is now read as 65535, the generation of a number never used again, in a table and in a cross-reference stream alike, and the file opens for editing. An entry in use with such a generation still cannot be trusted, and the cross-reference is rebuilt as before.

### Tests
- `kernkraft-pdf/tests/file/xref_table.rs`: a table whose head has generation 65536 or 99999, with a second free entry of 65536, keeps its table, reads both as 65535 and reports the diagnostic once, at the first entry.
- `kernkraft-pdf/tests/file/xref_stream.rs`: the same through a cross-reference stream with third fields of 65536 and of the largest 8-byte value, reported once at the stream's object.
- `kernkraft-pdf/tests/session/free_list.rs`: a file whose head has generation 65536 opens with its table and one diagnostic, takes an edit session, and an update that frees an object writes entry 0 with generation 65535; the reopened file reports only the original entry.

### Results
- 2802 tests across 113 suites, all passed (302s, CachyOS x86-64, rustc 1.99.1).

## [0.2.7.2] - 2026-12-12 21:38 (IST)

A PDF that can be read but not edited in place now opens to view. Still alpha.

### Fixed
- **A PDF whose cross-reference had to be rebuilt opens to view** ([#25](https://github.com/verycareful/kernkraft/issues/25)). `Engine::open` refused it with `RebuiltNotEditable`, so a file kernkraft could read, render and search could not be opened at all in Kern Desktop or Kern Android. It now opens for reading only. Its pages read, draw and search as any other; every edit, undo, redo, save, `append_since` and `confirm_appended` on it answers `RebuiltNotEditable` before doing any work, and `compact` writes a copy that opens for editing. An earlier revision of a file is held the same way, with `RevisionNotEditable`.

### Changed
- The answer of `Engine::open` (`pdf_open` in `kernkraft-tauri`, `open` in `kernkraft-jni`) carries `editable`, and when it is false, `not_editable`: `RebuiltNotEditable` or `RevisionNotEditable`.
- On a document held for reading only, every block of `Engine::text` is `editable: false`, with the document's reason as its `reason`. `page_fonts` answers as on any document.
- `kernkraft_pdf_engine::Session` holds either an `EditSession` or a document for reading only (`Held`). `Session::new(EditSession)` is replaced by `Session::open(Document)`, which decides which; `Session::edit` and `Session::edit_mut` answer the refusal on a read-only session, and `undid` and `redid` return a `Result`. `NotEditable` names why a document is held for reading.
- `pdf_compact_file` in `kernkraft-tauri` is documented for a file not open in a session; `pdf_compact` works on a read-only handle.

### Tests
- `kernkraft-pdf-engine/tests/read.rs`: a sound file opens editable; a file with a rebuilt cross-reference opens read-only with its reason; its page size, rendered pixels, text lines and search matches equal those of the sound file; every one of its text blocks is not editable for the document's reason; an edit, undo, redo, save, append and confirm are each refused, write no file and leave the revision at 0; its compacted copy opens editable and takes an edit; an earlier revision of a saved file is a read-only session with `RevisionNotEditable`.
- `kernkraft-tauri/tests/pdf.rs`: a rebuilt file opens through `pdf_open` for reading, refuses an edit and a save, is left untouched, and `pdf_compact` of its handle gives an editable copy.
- `kernkraft-jni/tests/session.rs`: `open` answers `editable: true` for a sound file, and a rebuilt file opens read-only through the bridge and refuses an edit.

### Results
- 2799 tests across 113 suites, all passed (275s, CachyOS x86-64, rustc 1.99.1).

## [0.2.7.1] - 2026-12-12 18:05 (IST)

A fix to the header check, so files written from 2027 on can carry their own year. Still alpha; no library code changes.

### Fixed
- **`scripts/check-headers.sh` accepts the year a file was written.** The copyright line must name one year, from 2026 to the current year by the clock of the machine running the check. Before this, only `2026` passed, so any file dated 2027 would have failed CI. A year in the future, a year before 2026, a range such as `2026-2027`, a two-digit year and another copyright holder all fail. A failing year is named in the error.

### Changed
- `CONTRIBUTING.md`: the copyright year is the year the file is written, as one year, and a file keeps that year when it is edited later.

### Tests
- `scripts/test_check_headers.py`: the current year passes, files from every year from 2026 to now pass together, and next year fails, as do 2025, a range, malformed years (`26`, `02026`, empty, `YYYY`) and another holder's line on its own. A second copyright line beneath ours passes.

### Results
- 2790 tests across 112 suites, all passed (270s, CachyOS x86-64, rustc 1.99.1).

## [0.2.7.0] - 2026-12-09 13:05 (IST)

### Added
- `kernkraft_pdf::render::LeftOut`: text a render did not draw. `FontUnavailable` is a font with no program of its own
  for which the application's font list holds no face, so none of its text is drawn. `GlyphMissing` is a glyph that
  the font program lacks or holds without an outline.
- `Raster::left_out`: the `LeftOut` list of one render. It belongs to that render alone, is not capped, names each
  font once, and is made again by every render of the same page. The document's diagnostics are capped and do not
  repeat a diagnostic, so they cannot answer for a single render.
- `Engine::render` answers `left_out`, an array of `{"kind", "font"}` objects: `kind` is `font_unavailable` or
  `glyph_missing`, and `font` is the name the page's resources give the font. The `nativeRender` export of
  `kernkraft-jni` returns the same answer. `Engine::render_size` is unchanged.

### Changed
- `Raster` has a new public field, `left_out`. Code that builds a `Raster` with a struct literal must give it.
- The `pdf_render` command of `kernkraft-tauri` answers one frame where it answered the bare pixels: a 32-bit
  little-endian length, that many bytes of the engine's JSON answer (`width`, `height`, `bytes`, `left_out`), then
  the pixels, which are laid out as before. A caller reads the length, skips the JSON or parses it, and takes the rest
  as the picture.

### Security
- `serde_json` 1.0.154 is replaced by 1.0.157, which is not affected by RUSTSEC-2026-0649, RUSTSEC-2026-0650 or
  RUSTSEC-2026-0659, and `serde` 1.0.229, which was yanked, by 1.0.230.

### Tests
- `kernkraft-pdf`: text that draws leaves nothing out; a glyph the font lacks is listed once; a font with no program
  and no font list is listed; a second render of the same page lists again; a font drawn with a face from the list
  leaves nothing out.
- `kernkraft-pdf-engine`: the answer of `render` names the font it could not draw; a second render lists it again; a
  page with no text has an empty list; each font a page cannot draw is listed; the answer of `render_size` has no list.
- `kernkraft-tauri`: the frame of `pdf_render` carries the list. The two existing render tests read the frame.

### Results
- 2790 tests across 112 suites, all passed (269s, CachyOS x86-64, rustc 1.99.1).

## [0.2.6.1] - 2026-12-04 15:49 (IST)

A fix in `kernkraft-xdg-apps`: a default application that a distribution or an administrator set is no longer reported as the user's choice. Still alpha; no signature changes.

### Changed
- **`AppRegistry::explicit_default` reads only the user's own association files**: those in `$XDG_CONFIG_HOME` and in `$XDG_DATA_HOME/applications`, desktop-specific names included. The application they name may be installed in any data directory. `AppRegistry::default_for` is unchanged and still reads every file.
- **The two can differ for a file in `$XDG_DATA_HOME/applications`**: a file of `$XDG_CONFIG_DIRS` ranks above it, so `default_for` returns the system's application while `explicit_default` returns the user's.

### Fixed
- **`explicit_default` counted system files**: a default named only in `$XDG_CONFIG_DIRS` or in a `$XDG_DATA_DIRS/applications` directory was returned as an explicit default.

### Tests
- `crates/kernkraft-xdg-apps/tests/default_for.rs` (4): `explicit_default` gives nothing for a default named only in a system file, reads both kinds of file in the user data directory, reads such a file even under a system configuration file, and does not fall through to a system file when the user's names nothing installed.

### Results
- 2779 tests across 111 suites, all passed (305s, CachyOS x86-64, rustc 1.99.1).

## [0.2.6.0] - 2026-12-04 13:12 (IST)

Three additions to `kernkraft-xdg-apps` for choosing default applications, and longer CI limits for package downloads. Still alpha; nothing existing changes except as listed under Changed.

### Added
- **`AppRegistry::explicit_default(mime, db)`**: the application chosen for a type, nothing inferred. It is the first installed one that a `[Default Applications]` group names for the type or one of its aliases; parent types, added associations and `MimeType=` play no part.
- **`set_defaults(desktop_id, mimes)`**: one application made the default for many types, in one `xdg-mime default` run. Every value is checked before anything runs, and an empty list runs nothing. On LXQt each type has a run of its own, because `xdg-mime` 1.2.1 stops there after the first type and reports success. A failure can leave some types set, and success is the exit status of `xdg-mime`, so a caller reads the defaults back.
- **`set_defaults_command(desktop_id, mimes)`**: the single run naming every type, or `None` for an empty list. It is not split for LXQt.
- **`MimeDb::types()`**: every type the MIME database lists, sorted and without repeats.

### Changed
- **`MimeDb::load` reads `mime/types`** besides `globs2`, `subclasses` and `aliases`. A line of it without a `/` fails the load with `MalformedMimeDb`.
- **CI** allows 40 minutes for each step that installs packages (from 10), and 75 for the `check` job (from 60).

### Fixed
- **CI failed when the package mirror was slow**: the step installing the readers reached its 10 minute limit while still downloading.

### Tests
- `crates/kernkraft-xdg-apps/tests/default_for.rs` (6): `explicit_default` for the exact type, across aliases, not from a parent or an association, past entries that are not installed, and by file priority with a desktop-specific list.
- `crates/kernkraft-xdg-apps/tests/mime.rs` (2): `types` merged over data directories, and a line without a `/`.
- `crates/kernkraft-xdg-apps/tests/set_defaults.rs` (1): against a stub `xdg-mime`, refused values and an empty list run nothing, one run takes all types, and LXQt gets a run per type.
- `crates/kernkraft-xdg-apps/src/launch.rs` (2): the arguments of the command, and when a run per type is used.

### Results
- 2775 tests across 111 suites, all passed (305s, CachyOS x86-64, rustc 1.99.1).

## [0.2.5.2] - 2026-12-04 11:21 (IST)

A maintenance release: a yanked dependency is replaced, and CI no longer downloads a JDK. Still alpha; no source code and no API changes.

### Changed
- **`pin-project-lite` 0.2.19** in `Cargo.lock`, from 0.2.17. It comes in through `zbus` and `tauri`.
- **The CI job that compares against other readers** uses the JDK 25 of the runner image, and installs only `qpdf`, `mupdf-tools`, `poppler-utils` and `fonts-dejavu-core`.
- **Dependabot** groups only the patch updates of cargo dependencies into one pull request; each minor or major update has its own.
- **Dependabot** proposes no new major version of `zbus`: `zbus` 6 depends on `socket2`, which `deny.toml` bans.

### Fixed
- **`cargo deny` failed on the 0.2.5.1 tree**: `pin-project-lite` 0.2.17 was yanked after 0.2.5.0, and `deny.toml` denies yanked crates.
- **The comparison with other readers could time out** while downloading the JDK from the package mirror.

### Handover
An application's own `Cargo.lock` decides what it builds, so moving the `kernkraft` tag does not move `pin-project-lite`. Kern Desktop's `src-tauri/Cargo.lock` also has 0.2.17 and its `deny.toml` denies yanked crates, so `pin-project-lite` has to be updated in that lockfile too. The Android graph of `kernkraft-jni` does not contain the crate.

### Results
- 2764 tests across 110 suites, all passed (307s, CachyOS x86-64, rustc 1.99.1).

## [0.2.5.1] - 2026-12-03 23:51 (IST)

PDFs from pdfLaTeX, and sans and monospaced text in fonts that are not embedded, draw on Android, and new text takes a text face before any other. Still alpha; nothing existing changes except as listed under Changed.

### Added
- **`FontList::covering_all(text, query)`** in `kernkraft-font`: the face of the whole list, closest in style to `query`, that has a glyph for every character of `text`.

### Changed
- **The face new text is set in** (`edit_text` and `add_text`, when the block's own font cannot show the text): the face the block's font was made from; else the first face of the named families that has every character, the families being the one asked for, then those of the block's kind (sans, serif or monospaced), then the other text families; else the face of the whole list closest in style that has every character. Before, when the named families failed, one face was tried, the first by file path among those closest in style that had the first missing character.
- **`Roboto`** is the last of the sans families and **`Droid Sans Mono`** the last of the monospaced ones that stand in for a font with no program, in rendering and in editing. A system with one of the families listed before them is as it was.

### Fixed
- **Type 1 `div` kept only its quotient**: it cleared the whole operand stack, so the numbers under the two it divides were lost. A glyph written as `86 27771 100 div hsbw`, as every glyph of `cm-super` is, failed and was not drawn: pdfLaTeX documents with the `T1` font encoding showed almost no text.
- **Fonts that are not embedded drew nothing on Android** when they asked for a sans or a monospaced face: no family of either list exists there. `Symbol` and `ZapfDingbats` still find none.
- **New text was written into the file in a decorative face** (small capitals or a script face on a phone) when no named family was in the list.
- **An edit was refused although a face of the list had every character**, when the one face tried did not.
- **The refusal named the wrong character**: when each character was in some face and no face had them all, `NoGlyphForCharacter` named the first character of the text. It names a character no face has, else the first that the preferred face lacks.

### Tests
- `crates/kernkraft-font/tests/type1.rs` (2): a side bearing under a `div` reaches `hsbw`, and a quotient joins the operand under it for `rlineto`.
- `crates/kernkraft-font/tests/list.rs` (1): `covering_all` wants one face with every character, whatever families are asked for.
- `crates/kernkraft-pdf/tests/edit_text/face.rs` (6, new): the block's kind before another text family, a text family before a face that sorts first, the one face with every character, and the character a refusal names in three cases.
- `crates/kernkraft-pdf/tests/raster/text.rs` (3): `Helvetica` with no program is drawn with `Roboto` and `Courier` with `Droid Sans Mono`, and the families listed before them still come first.

### Results
- 2764 tests across 110 suites, all passed (305s, CachyOS x86-64, rustc 1.99.1).

## [0.2.5.0] - 2026-12-01 18:18 (IST)

An application can set an environment variable for itself that the programs it starts do not inherit. Still alpha; nothing existing changes except as listed under Changed.

### Added
- **`set_own_default(key, value)`** in `kernkraft-xdg-apps`: sets `key` to `value` in the calling process when it is unset, and records the name in `KERNKRAFT_OWN_VARS` (names separated by `:`). A `key` the user already set is left as it is and not recorded. A `key` inherited together with its record (the application restarting itself) stays recorded. It changes the process environment, so it is called first thing in `main`, before any thread starts. Kern Desktop uses it for `WEBKIT_FORCE_VBLANK_TIMER`.

### Changed
- **A started program does not get the application's own variables**: every program started through `kernkraft-xdg-apps` (`launch`, `launch_in_terminal`, the default application of a file, and `xdg-mime` for `set_default`) gets the environment without the variables named in `KERNKRAFT_OWN_VARS` and without that record. This applies inside an AppImage and outside one. Inside one, the bundle's variables are removed as before, and a variable that is both a bundle variable and recorded is removed. A variable the user set is not recorded, so it still reaches the program.

### Tests
- `crates/kernkraft-xdg-apps/src/own_env.rs` (6, new): an unset variable is set and recorded; a value the user set, an empty one included, is left alone and not recorded; an inherited own variable stays as it is; a new name is added to an existing record; a recorded name whose variable is gone is set again without a second entry; empty entries in the record are skipped.
- `crates/kernkraft-xdg-apps/src/bundle_env.rs` (4): own variables and their record are removed outside a bundle and inside one; a variable the user set is not removed; a removal wins over a bundle change to the same variable.
- `crates/kernkraft-xdg-apps/tests/own_env.rs` (1, new): a launched program does not see a variable set with `set_own_default` or the record, and does see one the user set.

### Handover
For Kern Desktop, tag `0.2.5.0`: bump the five `tag =` lines in `src-tauri/Cargo.toml`, run `tools/lock-git-form.sh`, and call `kernkraft_xdg_apps::set_own_default("WEBKIT_FORCE_VBLANK_TIMER", "1")` first in `run()`. Kern Android does not use `kernkraft-xdg-apps` and needs nothing.

### Results
- 2752 tests across 110 suites, all passed (355s, CachyOS x86-64, rustc 1.99.1).

## [0.2.4.0] - 2026-11-26 23:07 (IST)

The text of a page is read once while no step changes it, and an annotation no longer makes the next text read start over. Still alpha; nothing existing changes except as listed under Changed.

### Changed
- **The kept text extractor survives a step that writes only annotations**: `kernkraft-pdf-engine` keeps, for each session, a text epoch for every snapshot. `addMarkup`, `addInk`, `addNote`, `editAnnotation` and `deleteAnnotation`, and the undo and redo of each, leave the epoch as it was; every other step (`rotate`, `reorder`, `remove`, `editText`, `addText`, and any kind of step added later) gives its snapshot an epoch nobody has had, and an epoch is never reused, so a step made after an undo cannot match one that was dropped. The `TextExtractor` the engine keeps is now keyed on the epoch and no longer on the revision, so an ink stroke does not throw away the structure-tree walk that building an extractor costs. Before, every step, an undo and a redo included, built a new extractor on the next read of the text. The annotation steps write the annotation's own objects, its appearance form and the page's `Annots`, and none of the page's content, resources, structure parents, structure tree or optional content, which are what the text layer reads; the kept extractor reads the snapshot it was built from, which differs from the session's only in annotations.
- **A page's text is kept**: the engine keeps the text of up to 8 pages for each session, the least recently used going first, keyed on the epoch and the page. A second `text` of a page, a `search` or `pageFonts` after it, and the page read again after an ink stroke, undo or redo of an annotation do not read the page again. The answer of `text` still carries the current `revision`, and a block index is still good only at the revision it was read at (`StaleBlock` otherwise). The editability of each block is worked out on every `text` call, as before.
- A build of the extractor that overlaps another request is kept when no step changed the text meanwhile; before, it was kept only when the revision had not moved.
- `Session::did` takes a second argument, `keeps_text`, and `Engine::text_page` returns `Arc<TextPage>`. Rust code that calls either directly needs the change; the wire does not change and `kernkraft-tauri` and `kernkraft-jni` need none.
- The doc comment of `text` says that one answer carries both the `lines` and the `blocks`, so an application that wants both asks once.

### Tests
- `crates/kernkraft-pdf-engine/tests/text.rs` (10, new): each of the five annotation steps keeps the extractor; the text read after an ink stroke equals a new extractor's; a content step builds a new extractor and an annotation after it keeps that one; an undo and a redo of an annotation keep it; an undo across a content step does not; a step made after an undo does not take the epoch of the one undone; a block read after an annotation is edited at the revision it was read at; a page is read once per epoch (the same page after an ink stroke, a new one after a rotation, the first again after an undo back); and the answer of `text` is the same before and after an annotation but for its `revision`.
- `crates/kernkraft-pdf-engine/src/engine.rs` (4, new): the cap of 8 pages and which goes first, a page kept twice is kept once, a page read at an epoch the session has left is not kept, and which steps get a new epoch.

### Handover
Nothing to change in Kern Desktop or Kern Android to take the tag `0.2.4.0` (no wire change; bump the pin and build). Kern Android can send one `text` request for a page where it sends two (`lines` and `blocks` are in one answer). After an annotation step the next `text` of a page costs the editability of its blocks only.

### Results
- 2741 tests across 109 suites, all passed (296s, CachyOS x86-64, rustc 1.99.1).

## [0.2.3.0] - 2026-11-26 19:11 (IST)

The size and place of an existing block of text can be set by an edit: both apps drag both sides of a block's box. Still alpha; nothing existing changes except as listed under Changed.

### Added
- **`left` and `width` on an edit of text**: `kernkraft-pdf`'s `TextEdit` gains `with_left` and `with_width`, and the `editText` op of `kernkraft-pdf-engine` gains the optional fields `left` and `width`. Both are fractions of the displayed page's width, the units of `addText`'s `at` and `width`. `width` is the width the text is broken to (it was the width of the block's widest line), and where a right-to-left paragraph ends: the start of its leftmost line plus the width. `left` is where the left edge of the block's rectangle stands: the whole block moves sideways by the distance from its rectangle's left edge to `left`, the first glyph keeping its place in the block, so a `left` read from the text layer moves nothing. A `width` alone keeps the left edge and a `left` alone keeps the width. The vertical position never changes. Both are measured on the displayed page: a turned page (`Rotate` 90, 180 and 270), a scaled or skewed text matrix and a form drawn under a `cm` are carried through the matrices to the units the lines are set in. With neither, an edit is as it was, byte for byte, and an empty text, which deletes the block, ignores both. A `left` or `width` that is not finite, a `width` of 0 or less, or a box wholly to the left or to the right of the page is `PdfError::Invalid`, which is kind `Invalid` on the wire as for `addText`; an unknown field is `BadRequest`, as every op's is. No adapter changes: `kernkraft-tauri` and `kernkraft-jni` pass the op as JSON.
  - Limit: an edit sets every line from the first glyph's origin, as it always did, so for a block whose first glyph is not its leftmost (an indented first line, or right-to-left text) the new rectangle's left can differ from the `left` asked for by that indent.

### Changed
- `Op::EditText` gains `left` and `width`, so Rust code that builds the op by hand needs the two fields. `TextEdit` is `non_exhaustive`, so its new fields break nobody.

### Tests
- `crates/kernkraft-pdf/tests/edit_text/edit.rs` (9): a width breaks the text at 72, 31 and 29 points, a width wider than the block's, a `left` moves every line by one distance and nothing else (against the plain edit's bytes), both, a `left` equal to the block's own is no move, a `left` moves by the rectangle's distance and not the first glyph's, an empty text ignores the box, nine boxes that are refused, and a box partly off the page is allowed.
- `rotated.rs` (3): `left` and `width` on a page turned 90, 180 and 270 with upright text, and on a page not turned. `bidi.rs` (4): a right-to-left line follows a wider box's right edge, `left` moves the block as a whole, both, and a narrower box breaks a paragraph with its right edge in the box. `form.rs` (1): a block in a form drawn under a `cm`, the form object unchanged.
- `crates/kernkraft-pdf-engine/tests/edit.rs` (7, new): the op parses with both fields, absent fields are unset, an unknown or mistyped field is refused, a width changes the lines, a `left` puts the block's left edge there, a box off the page is `Invalid` and changes nothing, and an empty text ignores the box.
- `crates/kernkraft-jni/tests/edit.rs` (2): both fields as JSON through the bridge, and a box off the page is `Invalid` while an unknown field is `BadRequest`.

### Handover
For Kern Desktop and Kern Android, tag `0.2.3.0`. The op: `{"op":"editText","page":1,"block":3,"revision":12,"text":"...","left":0.1,"width":0.5}`, `left` and `width` optional. Send the `rect` left the text read gave as `left` to move nothing; the left side of a box dragged sets `left`, the right side sets `width` (the new right edge minus `left`, or minus the rectangle's left when `left` is not sent). Kern Desktop bumps the five `tag =` lines in `src-tauri/Cargo.toml`, runs `tools/lock-git-form.sh`, adds `left` and `width` to `editText` in `src/ipc/pdf.ts` and builds the block box's two side handles. Type 3 text is still refused (`Type3Font`), so the apps keep their message for it.

### Results
- 2727 tests across 109 suites, all passed (305s, CachyOS x86-64, rustc 1.99.1).

## [0.2.2.0] - 2026-11-26 16:34 (IST)

What Kern Android's PDF editor needs from the engine: new text on a page, the fonts of a page, which lines of a block wrapped, and a substitute-font note that is no longer empty. Still alpha; nothing existing changes except as listed under Changed.

### Added
- **`add_text`, new text on a page**: `kernkraft-pdf` gains `add_text(document, page, follow, new, progress)`, with `Follow` (`Nearest(&TextPage)` or `Block(&TextBlock)`), `NewText` (the text, `at`, `width`, a `TextStyle` and the font list) and `TextAdded` (the document, the lines, the `family` used, the block followed and the font substitutions). The box is `at`, its top left corner, and `width`, as fractions of the displayed page; the lines grow downward from the top, the first baseline the face's ascent below it, and the text stands upright on a turned page. The text is a `q ... Q` in a content stream of its own, added after the page's last stream, so the page's streams are not changed. Its font, size and colour are those of the text block nearest the box (the nearest block that can be edited, is horizontal and is not invisible), or of the block `Follow::Block` names: the block's font is used again when it can show the text, otherwise the list face of its family is embedded as a subset (a `FontSubstituted` diagnostic and a `substitutions` entry); the size is the one the reader sees, the font size carried through the text matrix and the CTM; the colour is converted to RGB through the document's colour spaces. `TextStyle` replaces the family, the size or the colour. A page with no text to follow takes the list face closest to Helvetica in black and needs the size (`PdfError::NoSizeForNewText`). A character no face has is `NoGlyphForCharacter`, and a block named by the caller that cannot be followed is `TextNotEditable`. Limits: the text is not in a tagged file's structure tree; it is one font, one size and one colour, with no shaping, as an edit is; a page whose content streams leave the graphics state changed places it by that state; a block painted with a pattern is refused until a colour is named.
  - `kernkraft-pdf-engine`: the op `addText {page, at, width, text, like?, family?, size?, colour?}` (`like` is `{block, revision}`, and a revision that is not current is `StaleBlock`), one undo step. The answer adds `lines`, `family`, `followed` (a block id, or null when no block was followed) and `notes`.
- **`block_style` and `blocks_by_distance`**: the font, whether it is embedded, the size on the page and the colour new text would take from a block, and the blocks of a page in order of their distance from a point.
- **`pageFonts`, the fonts of a page**: a read of `kernkraft-pdf-engine` (`Engine::page_fonts`) and the native `nativePageFonts` of `kernkraft-jni`. Each entry has the font, whether it is embedded, the size, the colour, the ids of the blocks that use it and their characters, most used first; with `near`, the entry whose block `addText` would follow there is marked `nearest`. Sizes are grouped to a hundredth of a point. It reads each block's font by running the page's content, which takes about 28 ms a page on the ISO 32000 specification, so it is a read of its own and `text` stays as fast. `kernkraft-tauri` has no command for it yet.
- **`TextBlock::wrapped_lines` and `wrapped` in `text`**: for each line of a block, whether it ended where the text wrapped. A PDF holds only where each glyph was drawn, so it is a judgement from the geometry: a line is a wrap when it stops short of the block's end edge (the left edge in right-to-left text) by less than the first word of the next line and a space would take. A block with one line its writer certainly ended (the next word would have fitted, or the next line starts with a list marker) has no wrapped line, as an address or a list has none, and neither has a block that does not run horizontally in one direction; the last line is never one. Centred and right-aligned text, and a block of two lines whose first is the longer, read as lines or as a two-line paragraph. A block is what the text layer makes of the lines: lines further apart than 1.7 times their size are blocks of their own, so on a double-spaced page every line is a block and every `wrapped` is false.

### Changed
- `Edited` gains `substitutions`, and `FontSubstitution` is new. Direct Rust callers that build an `Edited` need the new field.
- `PdfError` gains `NoSizeForNewText`; a `match` on it with no wildcard needs the arm.

### Fixed
- **The `notes` of an edited block were always empty**: the engine found the fonts an edit replaced by comparing the document's diagnostics before and after, but both shared one log and the edit had already written its diagnostic into it. A repeated substitution of the same font on the same block is also logged once, so a comparison would have missed it. `edit_text` now returns the substitutions it made, and the engine writes `notes` from them: a block of Helvetica edited with letters it cannot show answers a note naming the page's font and the family used, the same edit again answers it again, and an edit in the block's own font answers none.

### Tests
- `crates/kernkraft-pdf/tests/edit_text/add.rs` (18 tests): the font, size and colour of the nearest block, a named block, each part of the style replaced, the first baseline against the ascent, the wrap to the width of the box, the size on a page that scales its text, invisible text passed over, the new stream beside the page's own, a list face embedded when the block's font cannot show the text, the family of a font used again, a page with no text (the size and the list face), a turned page, boxes that are not on a page, the order by distance, and the style of a block.
- `crates/kernkraft-pdf/tests/text/wrapped.rs` and `bidi.rs`: a paragraph set to a column, a line that stops where the next word fits, an address, lists marked with a dash, `1.` and `a)`, what is and is not a marker, one line, two lines, a turned page, and a right-to-left paragraph and block.
- `crates/kernkraft-pdf/tests/edit_text/edit.rs`: a substitution is reported with its family, an edit in the block's own font and a named family report none, and the same edit made twice reports the substitution both times though the log keeps it once.
- `crates/kernkraft-jni/tests/edit.rs`: through the bridge, `notes` of an edit that needs a list face (also after an undo), `wrapped` of a paragraph and an address, the fonts of the sample with the nearest marked, one entry for a paragraph of one font, new text on the sample followed by one undo and a redo, a named block with the style replaced, a stale named block, and a page with no text.

### Results
- 2701 tests across 108 suites, all passed (346s, CachyOS x86-64, rustc 1.99.1).

## [0.2.1.0] - 2026-11-25 23:18 (IST)

A file whose cross-reference was rebuilt can now be repaired by an application. Still alpha; one operation is added and nothing existing changes.

### Added
- **`compact_file`, a compacted copy of a file by path**: a file whose cross-reference was rebuilt is refused by `open` with `RebuiltNotEditable`, so it has no session and `compact` could not be reached for the very files the error says to compact. `compact_file` takes `path`, `password`, `out` and an optional `job`, reads the file as `merge` and `extract` do, and writes it whole as the new file `out`, with a cross-reference that is not rebuilt. The source is read and never changed, `out` is created and never replaces a file (`Exists`), and a failure or a cancelled job leaves no file behind. The copy opens as an editable session, so an application repairs a file by writing the copy to a new path and editing that.
  - `kernkraft-pdf-engine`: `stateless::{CompactFileRequest, compact_file}`, which returns `out`.
  - `kernkraft-jni`: the native `nativeCompactFile`, and `Bridge::compact_file` and `stateless::compact_file` as request strings; the answer has `path`, as `compact` does.
  - `kernkraft-tauri`: the command `pdf_compact_file`, `Kernkraft::pdf_compact_file`, and the permission `allow-pdf-compact-file`, which the default permission set grants.

### Tests
- `a_file_with_a_rebuilt_cross_reference_compacts_to_a_new_file_that_opens_for_editing` in `kernkraft-jni`: a copy of `testdata/kern-sample.pdf` whose `startxref` names an offset past the end of the file is refused by `open` with `RebuiltNotEditable`; `compact_file` writes a copy of 2 pages that opens as a session, and the source is byte for byte what it was.
- `compact_of_a_file_never_replaces_a_file_that_is_there` and `compact_of_a_file_that_is_not_there_makes_no_file` in `kernkraft-jni`: a taken `out` is `Exists` and keeps its bytes; a missing source is `NotFound` and makes no file.
- `a_file_with_a_rebuilt_cross_reference_compacts_to_a_new_file_and_the_original_is_untouched` in `kernkraft-tauri`: the same through `pdf_open` and `pdf_compact_file`, with the page count of the copy and a second call refused as `Exists`.
- `a_cancelled_compact_of_a_file_makes_no_file` in `kernkraft-pdf-engine`: a job cancelled before the request begins stops it with `Cancelled` and writes no file.

### Results
- 2659 tests across 108 suites, all passed (326s, CachyOS x86-64, rustc 1.99.1).

## [0.2.0.0] - 2026-11-25 19:15 (IST)

kernkraft reads, edits, writes and renders PDF with code of its own. `lopdf`, MuPDF and the code derived from Qyra are gone, and no part of the PDF stack is ported from another suite: every format is implemented from its specification, cited by clause in the file headers. Three crates are new (`kernkraft-font`, `kernkraft-pdf-engine`, `kernkraft-jni`), `kernkraft-pdf` is rewritten and its API changes throughout, and `kernkraft-tauri` gains the PDF commands. Still alpha: a direct Rust caller of `kernkraft-pdf` must port to the new API.

### Added
- **`kernkraft-pdf`, a PDF library written from ISO 32000-1.** What it holds:
  - **Syntax and sources**: a lexer, parser and serialiser that keep the byte span of every object; `Source` with `MemorySource` and `FileSource` (random access by offset, a file that shrinks is `ExternalModification`); a `Diagnostic` for every defect that is tolerated, so a file is never silently repaired. Table C.1 values passed are diagnostics, the library's own caps (nesting, name and token length, string size, decoded size, operation count, glyphs per page, image pixels) are `LimitExceeded` errors.
  - **Stream filters**: ASCIIHex, ASCII85, RunLength, LZW, Flate (our RFC 1950 framing over `flate2`'s Rust backend) and the TIFF 2 and PNG predictors, with the cap on decoded size an argument of every decode; and the image codecs DCT (JPEG), JPX (JPEG 2000), JBIG2 and CCITT fax, strict where they can be (damage they would repair is an unusable image with a diagnostic).
  - **File structure**: cross-reference tables and streams, hybrid files, object streams, the `Prev` chain, and a rebuilt cross-reference when the file's own is damaged (`XrefRebuilt` says where). The element cap and the entry cap are set by the application (`ReadLimits`, `OpenOptions`), since a desktop affords more than a phone.
  - **Encryption**: the standard security handler, revisions 2 to 6 (RC4 40 and 128 bit, AES-128, AES-256), owner and user passwords tried in the form each revision defines, PDFDocEncoding and our own SASLprep (RFC 4013), crypt filters, files whose attachments only are encrypted (opened with the empty password, attachments locked until `unlock_attachments`). Permission bits are reported, never enforced. An encrypted document is written encrypted.
  - **Document model and writer**: immutable `Document` snapshots over one file with a bounded object cache, `ObjectBuilder` and `ContentBuilder`, the page tree with inherited attributes, name and number trees, text strings and dates. The full writer makes a compacted copy that keeps untouched objects as their original bytes, matches the source's cross-reference form, and renumbers only a sparse file; the incremental writer appends one update of every difference from the opened bytes.
  - **`EditSession`**: snapshots with undo and redo, `save` (the opened bytes plus one update, atomically, with `ModDate` set from a date the caller gives), and `append_since` and `confirm_appended` for an append-only provider. A rebuilt file and an earlier revision view are refused for editing (`RebuiltNotEditable`, `RevisionNotEditable`). An `Info` that is not a dictionary is kept as it is, no `ModDate` is set, and `InfoNotDictionary` says so.
  - **Document features**: page labels, destinations (explicit, named, by string), actions, file specifications, the outline as a flat list in reading order, attachments (the `EmbeddedFiles` tree and file attachment annotations, checked against `Size` and `CheckSum`), an active-content report (scripts, `Launch`, `GoToR`, `GoToE`, `SubmitForm`, `ImportData`, `URI`, XFA), revisions, signature fields with their coverage and DocMDP `P` (no certificate is read and no digest computed), and links with `Document::locate`.
  - **Page operations**: `rotate`, `reorder`, `remove`, `extract`, `split_ranges`, `split_per_page`, `split_by_bookmarks` and `merge`, each taking `&Document` and giving a new one. The outline, destinations, form, tagged structure, page labels and every other reference to a removed page are kept in agreement; a page keeps its label. `merge` carries everything document-wide (outline, named destinations and the other name trees, the form with colliding names renamed, labels, the tag tree, optional content) and reports what it cannot carry.
  - **Fonts, read side**: font dictionaries of every kind, encodings, `Differences`, the 59 predefined CMaps of Table 118 and embedded CMaps, ToUnicode, widths, vertical metrics, Type 3, and the text of a character by the order of 9.10.2. Bundled data: the Adobe Glyph List, the predefined CMaps (about 1.5 MB of read-only data in the binary), and the metrics of the Core 14 fonts.
  - **Content interpreter**: every operator of Table 51 through a `Device` trait, with operator spans back into the stream, forms, marked content and optional content (`BaseState`, `ON`, `OFF`, `AS`, `OCMD` with `P` and `VE`).
  - **Colour**: Device spaces, CalGray, CalRGB, Lab, ICCBased (through `moxcms`), Indexed, Separation, DeviceN and Pattern spaces, and functions of types 0, 2, 3 and 4.
  - **Images**: image XObjects and inline images, stencil masks, colour key, explicit and soft masks, `Matte`, JPX opacity, `Decode`.
  - **Renderer**: `render::render_page` to straight RGBA8 over `tiny-skia`: paths, clips, strokes (a stroke under one device pixel is drawn one pixel wide), text in every rendering mode, Type 3 glyphs, images, shadings of types 1 to 7, tiling and shading patterns, all 15 blend modes, isolated, non-isolated and knockout groups, soft masks, and annotation appearances (`NoRotate` and `NoZoom` honoured). A font with no usable program is drawn from a face of the application's `FontList` matched by name and style; bold and italic are not synthesised and the glyphs are not scaled to the PDF's widths. Content that is not drawn is reported as `NotRendered`, once a page. `Document::page_geometry` and `render::raster_size` give the size every fraction and render is measured against.
  - **Text layer**: `TextExtractor` and `Document::text_page` give blocks of lines of characters, each with the rectangle and the glyph's own `quad` on the displayed page (fractions, y down), in the reading order of the structure tree on a tagged page and by cuts at the widest empty band otherwise. Superscripts and subscripts stay on their line, a fraction bar parts a numerator from the line below, text drawn twice is read once, `ActualText` is read. Search folds case and compatibility forms, takes whole words, and a match may span a line-end hyphen and the break.
  - **Annotations**: `Document::annotations`, and `add_annotation`, `edit_annotation`, `delete_annotation` for highlight, underline, strikeout, ink and note annotations with appearance streams; an edit keeps every entry it does not name; delete takes replies, the pop-up and the structure tree entries with it.
  - **Font embedding**: `FontEmbedder` writes a Type 0 font (CIDFontType2 for TrueType, CIDFontType0 for OpenType CFF) of the glyphs shown, with `ToUnicode`, measured descriptor values and a deterministic subset tag; a variable font or a CFF2 font embeds at the instance asked for, named by Adobe Technical Note 5902.
  - **Text editing**: `Document::text_block_editability`, `delete_text_block` and `edit_text` replace a block's text, set in the block's width with line breaks from UAX #14, in the block's own font when its encoding and program cover the new text, else in a face of the `FontList` (embedded, with a `FontSubstituted` note). Removed glyphs are made up for by `TJ` numbers so the text after them does not move, and the glyphs of the block's own showing operations that lie wholly off the page go with it. A shared stream, form or `Resources` dictionary is copied, never changed in place. Rotated, skewed and mirrored blocks edit on the first glyph's own matrix. A block that cannot be edited says why (`EditBlocker`): no glyphs, not on the page, a Type 3 font, a clipping render mode, a split across streams, vertical writing, an unterminated text object, a change of state before the end of the text, text of no size, a form whose content the structure tree names (`TaggedFormContent`). There is no shaping: ligatures, kerning, combining marks and scripts that join are drawn one character to one glyph.
- **Right-to-left and mixed text**: the text of a page is in logical order (UAX #9 through `unicode-bidi`), each glyph keeping the rectangle where it is drawn, so an application's hit testing and selection must not assume that the characters of a `TextLine` run left to right (`TextLine::visual_index`, `visual_chars`; `Selection` and match rectangles are one rectangle for each stretch of a line). An edit of such text is reordered to visual order and set against the block's right edge, a mirrored bracket in a right-to-left run is set as its mirror image with the character typed as its `ActualText`, and a character with only a best-fit mirror image or none is refused with `PdfError::MirroredGlyphNotSet`. The mirroring table is generated from Unicode 16.0.0 data.
- **Text of no size**: a glyph of font size 0, or under a matrix that leaves it no height or no width, is listed in a block of its own at the end of the page, flagged `TextChar::sizeless` (a point for `rect` and `quad`). A search finds it, a point never lands on it, and an edit of that block is refused with `EditBlocker::NoSize`; its glyphs stay in the file. Direct Rust callers that build a `TextChar` need the new field.
- **The text of TeX fonts**: the glyph names of Computer Modern, the math extension and symbol fonts and the XY-pic fonts' unnumbered names that the Adobe Glyph List lacks (`mapsto`, `parenleftbig`, `vextendsingle`, `braceex`, 132 names) have text. A name that is a letter and a number (`a1`, `d47`) is left as it is, since another font gives it another meaning.
- **DeviceCMYK through a profile**: DeviceCMYK, and every colour that falls back to it, is converted through the first usable CMYK profile of the file's output intents, else the application's (`Document::set_cmyk_profile`, `CmykProfile::{from_bytes, from_file}`), else the bundled `FOGRA39L_coated.icc`, so a printed colour looks printed (cyan is about (0, 161, 228), not (0, 255, 255)). `ColourSpace::DeviceCmyk` now carries its `CmykProfile`; a page's `DefaultCMYK` still comes first. There is no black point compensation and the intent is relative colorimetric, as for ICCBased. Added: `CmykProfile`, `CmykSource`, `BUNDLED_PROFILE`, `Document::{cmyk_profile, device_cmyk, use_cmyk_profile}` and `IccBased::from_profile` taking the profile.
- **`kernkraft-font`, a core crate for font files**: `Program` reads TrueType and OpenType (through `skrifa`), bare CFF (through `read-fonts`) and Type 1 (our reader: PFA, PFB and the PDF `FontFile`, eexec and charstring ciphers, flex, `seac`; nothing is run) behind one interface of glyph lookup (by name, Unicode, `cmap` subtable, built-in code or CID), advances, outlines and metrics. `FontList::index` builds a list from the paths an application hands in by reading only the directory and the small tables, so the 1199 faces of a desktop's font folders index in under half a second. `Query` and `best`, `by_family` and `covering` choose from it by the CSS Fonts Level 4 matching order, with a variable font's named instances as faces and a requested weight matched on the `wght` axis. `subset` reduces an sfnt to the glyphs a document shows, at a chosen instance (`Variations`, `Axis`, `AXIS_WEIGHT`, `AXIS_ITALIC`, `AXIS_SLANT`). WOFF and WOFF2 are not read, a bitmap-only font has no outlines (`FontError::NoOutline`), and a bare CFF with several fonts reads the first.
- **`kernkraft-pdf-engine`, a core crate for a PDF session**: `Engine` holds open documents behind handles that are never reused and gives each adapter the same typed operations (open, close, page info, text, search, links, annotations, apply, undo, redo, save, append, compact, render and its size, system fonts, CMYK profile, merge, extract, split), each taking a request type that denies unknown fields and answering `Fields` or a `WireError` with a `kind`, a `message`, and the `path` and `details` of a filesystem failure. A session keeps one text extractor for each revision of its document. Paths are `PathBuf`, so a file whose name is not UTF-8 opens, merges, splits and saves. The adapter hands in the `OpenOptions`, so each device sets its own limits.
- **Jobs**: the long requests (`text`, `search`, `apply` of a text edit, `save`, `append`, `compact`, `render`, font indexing, `merge`, `extract`, `split`) take an optional `job` number the application chooses. `Engine::cancel_job` stops it and `Engine::job_progress` reports `done`, `total` and `stage`. A cancelled request fails with `Cancelled` and leaves nothing behind: `save`, `append`, `compact` and a new file write nothing, an edit leaves the revision as it was. Closing a document stops its jobs, and a closing window stops its merges, extracts and splits. A cancel that reaches the engine before its request is kept (at most 64) and applies when the job begins. Added: `jobs::{JobId, JobRequest}`, `TextRequest`, and the `job` field of the request types; `Engine::save` and `Engine::text_page` take the new parameters, and the stateless functions take `&Engine`.
- **`kernkraft-jni`, the JNI adapter for Kern Android**: `libkernkraft_jni.so` exports `dev.kern.pdfbridge.KernkraftPdf` with 22 natives (`nativeOpen`, `nativeClose`, `nativePageInfo`, `nativeText`, `nativeSearch`, `nativeLinks`, `nativeAnnotations`, `nativeApply`, `nativeUndo`, `nativeRedo`, `nativeAppendSince`, `nativeConfirmAppended`, `nativeCompact`, `nativeSetSystemFonts`, `nativeSetCmykProfile`, `nativeRenderSize`, `nativeRender`, `nativeMerge`, `nativeSplitRanges`, `nativeExtract`, `nativeCancelJob`, `nativeJobProgress`). Each takes one JSON request string and answers one JSON string, with `"ok":true` or `{"ok":false,"kind","message"}`; a render goes into a direct buffer. A panic is caught and answered as `Panic`. Android limits: 1,048,576 elements to an object and 16,777,216 cross-reference entries. It builds for `aarch64-linux-android`, `armv7-linux-androideabi` and `x86_64-linux-android`. It is the one crate that depends on `jni`; `deny.toml` bans it elsewhere.
- **`kernkraft-tauri` PDF commands**: `pdf_open`, `pdf_close`, `pdf_page_info`, `pdf_text`, `pdf_search`, `pdf_links`, `pdf_annotations`, `pdf_apply`, `pdf_undo`, `pdf_redo`, `pdf_save`, `pdf_compact`, `pdf_set_system_fonts`, `pdf_set_cmyk_profile`, `pdf_render_size`, `pdf_render` (raw bytes), `pdf_merge`, `pdf_extract`, `pdf_split`, `pdf_cancel_job` and `pdf_job_progress`, each with a permission of its own. `pdf_open` answers the file's stamp, taken before the file is read, and `pdf_save` takes an `Expect` (`unchanged`, `nothing`, `anything`) and answers the stamp of what it wrote, so a file replaced in between is refused and never overwritten. A document belongs to the window that opened it and closes with it. Desktop limits: 4,194,304 elements to an object and 67,108,864 cross-reference entries. The font folders are `~/.fonts`, `$XDG_DATA_HOME/fonts` and `fonts` under each `$XDG_DATA_DIRS`.
- **Dependencies**: `flate2` (Rust backend only, no C zlib), `weezl`, `aes`, `cbc`, `rc4`, `sha2`, `unicode-normalization`, `unicode-linebreak`, `unicode-bidi`, `moxcms`, `tiny-skia`, `skrifa`, `read-fonts`, `subsetter`, `zune-jpeg`, `hayro-jpeg2000`, `hayro-jbig2`, `hayro-ccitt`, `jni`, `getrandom` and `jiff`. None is an HTTP, socket or async runtime crate, and `cargo deny` still enforces it.
- **Checks against other tools**: `scripts/check-interop.sh`, `check-page-ops.sh`, `check-session.sh`, `check-render.sh`, `check-annot.sh`, `check-font.sh`, `check-edit-text.sh`, `check-text.sh` and `check-jni.sh` hold what kernkraft writes or draws to `qpdf --check`, `mutool info`, `pdftotext`, `pdffonts` and `pdftoppm`; `check-text.sh` compares word positions with `pdftotext -bbox` through `scripts/compare_bbox.py`, which judges each word along its own axis and allows for turned, leaning, split and regrouped words. Each exits 1 when it checked nothing. The CI job `oracles` runs them on `testdata/`. MuPDF is not a dependency of any crate: `mutool` is only a checking program.
- **Notices** for what is bundled: `NOTICE` lists the Unicode data and `unicode-bidi`, `FOGRA39L_coated.icc`, the TeX glyph names, the Adobe Glyph List, `cmap-resources` and the Core 14 AFM metrics; the profile also carries its licence beside it in `crates/kernkraft-pdf/assets/`.

### Changed
- **Breaking: `kernkraft-pdf` has a new API.** The page operations (`rotate`, `reorder`, `remove`, `extract`, `split_ranges`, `split_per_page`, `split_by_bookmarks`) take a `&Document` and give a `Document`; `merge` takes `&[&Document]`, the `OpenOptions` of the result and a `Progress`; a result is saved with `write::save_compact` or pushed onto an `EditSession`. `Document::open(path, &OpenOptions, password)` replaces `load`.
- **The trash's `DeletionDate` is read through `jiff`** instead of `chrono`: the same 19-character `YYYY-MM-DDThh:mm:ss`, local time from `TZ` or `/etc/localtime`, equal to `date` for named zones and for an unset or invalid `TZ` (UTC).
- **`deny.toml`** bans `jni` except as a dependency of `kernkraft-jni`, and CI runs `cargo deny` on the Android graph of `kernkraft-jni` alone, for the three Android targets.
- **CI** installs `qpdf`, `mupdf-tools`, `poppler-utils`, a headless JDK and `fonts-dejavu-core` for the `oracles` job; `libclang-dev`, `libfontconfig1-dev` and `libfreetype-dev`, which were MuPDF's build, are no longer installed.
- `CONTRIBUTING.md` names `kernkraft-jni` as an adapter crate, and `SECURITY.md` no longer names MuPDF.

### Fixed
- **Extended attributes and POSIX ACLs were lost under `rustix` 1.1.6** (RUSTSEC-2026-0486): `getxattr` and `listxattr` return an empty result for an empty buffer there, so the size query of `kernkraft-fs` read every attribute as empty and an atomic save or a copy dropped them. The size is now asked with `getxattr_query` and `listxattr_query`, and a size of 0 returns an empty value without a read. `kernkraft-fs` passed slices, never a spare-capacity buffer, so the advisory's unsound path was not reached.

### Removed
- The `lopdf` dependency and its re-export (`pub use lopdf`), the functions `load`, `load_bytes`, `save`, `to_bytes`, `page_count` and `flatten_page_tree`, and `PdfError::Parse`.
- MuPDF: the `render` feature, the `mupdf` dependency, `render_page(path, page, width)`, `Renderer`, `RenderedPage`, `page_size_pt`, `MAX_RENDER_DIMENSION` and `PdfError::Render`. `kernkraft_pdf::render` is the new renderer and takes a `&Document`.
- The code derived from Qyra (`pages.rs`, `split.rs` and `merge.rs`) with its copyright lines, and the Qyra sentence of the README's licence section.
- `chrono`.

### Security
- **`rustix` 1.1.6** (RUSTSEC-2026-0486), **`url` 2.5.9** (RUSTSEC-2026-0592, a stack overflow in `Url::origin()` on nested `blob:` URLs, reached only through Tauri's tooling; no code of ours calls it) and **`cookie` 0.18.3** (RUSTSEC-2026-0594). `chrono` is replaced by `jiff` (RUSTSEC-2026-0543, unmaintained).
- **A file cannot make the library panic or run without bound.** The format layers have a mutation test (every truncation and one-byte substitution of a fixture) that asserts a typed error or a success; nesting, element counts, cross-reference entries, decoded stream size, operation counts, glyphs per page, image pixels, mesh elements and render size are capped, and passing a cap is an error, never a shortened result.

### Tests
- **Format layers**, each with integration tests in `tests/` mirroring `src/` and unit tests beside the code, expectations worked out from the clause or from how the fixture is built: syntax (110), filters (120, and 32 for the image codecs, with the CCITT bits written from the T.4 and T.6 tables and the JBIG2 stream of the specification's own examples), file structure (104), encryption (51, with RC4 against RFC 6229, CBC against NIST SP 800-38A, SASLprep against RFC 4013), the document model and writer (65), document features (74), page operations (73, merged outputs checked with `qpdf`), the edit session (51).
- **Fixtures**: `testdata/encrypted/` holds 20 PDFs (the plain file and 19 variants: RC4 40 and 128 bit, V4 with RC4 and AES-128, AES-256 revisions 5 and 6, restricted permissions, cleartext metadata, object streams, no user password, accented and UTF-8 passwords, attachments only), made by `scripts/make-encrypted-fixtures.py`; `testdata/image/` holds codec fixtures made from synthetic images; `testdata/icc/cmyk-grey-by-black.icc` is a CMYK profile whose lightness follows black ink alone, so its colours are derived from its table. The pixel arithmetic of every renderer test is worked out on the numbers of the page.
- **Fonts**: `kernkraft-font` (with fonts written table by table: a Type 1 with its own copy of the cipher, a TrueType, a bare name-keyed and CID-keyed CFF, a collection, variable fonts with `fvar` and `gvar`), PDF fonts (87), the glyph-name tables, and font embedding read back through the library's own reader and drawn.
- **Content, colour, images, rendering**: the content interpreter (164, arithmetic of 9.4.4 by hand), colour spaces, functions and ICC (68 and 23 for CMYK: a damaged output intent is reported once and the conversion goes on, the application's profile loses to the file's), images (51), the renderer (paths, geometry, text and robustness 67, shadings 27, patterns 14, transparency 35 with every blend mode's formula worked out, annotations 18, embedded fonts 3, corpus files drawn at the size their boxes give).
- **Text**: the text layer (83, with the structure tree, search, links and destinations), logical order (the algorithm exhaustively over every level sequence to length 6 against `reorder_visual`, and layout of Hebrew on a font with named glyphs), text of no size (6), ActualText, a fraction bar and scripts, a vertical stack of one letter, an `Info` that is not a dictionary (4), annotations (56 and the renderer's 8), text editing (editability, removal, replacement, forms, rotated, skewed and mirrored matrices, off-page glyphs, right-to-left and mixed text, the session), each derived from Courier's 600 units at 10 points on a 612 by 792 point page.
- **Adapters**: `kernkraft-pdf-engine` (the session registry, one extractor for each revision, errors with their path, saves against a changed file, and the job table: a cancelled save, append, compact, merge, extract, split, render, text, search, text edit and font index each stop with `Cancelled` and leave nothing); `kernkraft-jni` (every export through its request string, a JVM oracle driving the host `.so` as Kern Android does); `kernkraft-tauri` (the commands as the webview writes them, window close).
- `copy_keeps_an_empty_user_xattr` in `kernkraft-fs`: an empty attribute is copied as an empty attribute.
- `scripts/test_compare_bbox.py` (50 tests of the text comparison, each worked out from the page sizes and tolerances).

### Results
- 2654 tests across 110 suites, all passed (269.4s, CachyOS x86-64, rustc 1.99.1).

## [0.1.3.1] - 2026-11-09 23:40 (IST)

A program started from an AppImage no longer inherits the AppImage's environment. Still alpha; no API changes.

### Fixed
- **A terminal, or any other program, started from an AppImage could fail to start**: the AppImage launcher points the environment at the bundle (`PYTHONHOME`, `PYTHONPATH`, `LD_LIBRARY_PATH`, `PERLLIB`, `QT_PLUGIN_PATH`, the GTK, GIO and GStreamer paths, and a bundle entry at the front of `PATH` and `XDG_DATA_DIRS`), and every program started from there inherited it. A program that embeds Python, kitty for one, stopped at start-up with `Failed to import encodings module` because `PYTHONHOME` named a directory with no standard library, while the application reported the launch as done. Programs started by `launch`, `launch_in_terminal`, `launch_groups`, `open_default` and `open_terminal`, and `xdg-mime`, now get the environment without the bundle.

### Changed
- **How the bundle is left**: when `APPDIR` is set, a variable whose entries all lie inside the bundle is removed, and in a list variable (separated by `:`) the entries inside the bundle are dropped and the rest kept in order, so a path of the user's own survives. `APPDIR`, `APPIMAGE`, `ARGV0` and `OWD` are removed. Nothing else is touched, and outside a bundle `APPDIR` is unset and the environment passes through as it is.

### Tests
- `a_started_program_does_not_inherit_the_bundle`: a program started under a bundle environment records the environment it got, with the bundle variables gone, `PATH` and `XDG_DATA_DIRS` shortened to the entries outside the bundle, and an unrelated variable kept.
- Unit tests of the rule: nothing changes outside a bundle; a variable that points only into the bundle is removed, including a path with a doubled `/`; list variables keep their other entries in order; a list left with only empty entries is removed; a directory that only shares the bundle's name as a prefix is not inside it; unrelated variables are left alone; the runtime variables are removed; a non-UTF-8 entry outside the bundle is kept byte for byte.

### Results
- 859 tests across 70 suites, all passed (23.9s, CachyOS x86-64, rustc 1.99.1).

## [0.1.3.0] - 2026-11-09 23:16 (IST)

The terminal a user chooses is now the terminal that opens, and kernkraft reads the terminal lists itself instead of running `xdg-terminal-exec`. Still alpha; the terminal functions of `kernkraft-xdg-apps` change signature, so a direct Rust caller must pass the new `TerminalPrefs`.

### Added
- **The Default Terminal Execution Specification, read natively**: `kernkraft-xdg-apps` reads `xdg-terminals.list` and `${desktop}-xdg-terminals.list` from the config directories, then `xdg-terminal-exec/` under the system data directories, and picks the first listed entry that is an installed terminal (`TerminalEmulator` category, not `Hidden`, `TryExec` present). An entry ID may carry an `:action`, which runs that action's `Exec`; `-` excludes an entry from fallback and `+` protects it from a later exclusion; lines that are not entry IDs are discarded. With no usable list, any installed terminal entry is used, tried in a fixed order (the user's data directory first, then the system ones, by desktop file ID), and `OnlyShowIn` and `NotShowIn` apply to that fallback only.
- **The terminal's own arguments**: the entry's `Exec`, then its `X-TerminalArgDir` (joined to the value when the key ends in `=`), then the execution argument and the command. The execution argument is `X-TerminalArgExec`, else the older `X-ExecArg` or `ExecArg`, else `-e`; an explicitly empty value omits it.
- **`TerminalPrefs`**: the user's terminal setting and the XDG directories to read the lists and entries from.

### Changed
- **The user's terminal setting is now the first choice.** The order is the setting, the terminal lists, `$TERMINAL`, then any other installed terminal. Before, `xdg-terminal-exec` came first and a terminal chosen in Kern's settings was used only when it was absent, so a system with `xdg-terminal-exec` opened its desktop's default terminal whatever the user had chosen.
- **A setting that names no executable is an error**, not a reason to open another terminal. `NoTerminal` names it. A `$TERMINAL` that names no executable is still skipped.
- **`xdg-terminal-exec` is no longer run.** Its job is done by the reader above, so a system without it opens a terminal too.
- **Breaking**: `terminal_command`, `terminal_command_for`, `open_terminal`, `launch_in_terminal`, `launch_groups` and `open_default` take a `TerminalPrefs` where they took the setting as an `Option<&str>`, and the terminal functions of `kernkraft-tauri` read the lists from the directories the plugin was given. Callers that go through the commands are unaffected.
- `NoTerminal` lists every source it tried, in the new order, with the reason each failed.

### Fixed
- **Selecting a terminal in Kern's settings could open another one**: on a system with `xdg-terminal-exec` installed, which picks the desktop's default terminal (Konsole on KDE), the setting was never reached.
- **No terminal opened on a system without `xdg-terminal-exec`** unless `$TERMINAL` or the setting was set, even with a terminal installed.

### Tests
- `setting_then_lists_then_env_then_installed`: each source beats the ones after it.
- `a_setting_naming_no_executable_is_an_error_not_a_fallback`, `an_empty_setting_counts_as_not_set`, `a_terminal_variable_naming_no_executable_is_skipped_and_named`.
- `list_files_are_read_in_decreasing_priority`, `a_list_for_another_desktop_is_not_read`, `list_syntax_comments_blanks_whitespace_and_directives`: list locations, desktop-specific lists in `$XDG_CURRENT_DESKTOP` order, comments, blank lines and directives.
- `the_first_listed_usable_entry_wins_and_unusable_ones_are_passed_over`, `tryexec_that_is_installed_counts`, `the_notes_say_why_each_listed_entry_was_passed_over`, `a_listed_action_runs_the_actions_exec`.
- `the_execution_argument_comes_from_the_entry`, `the_directory_argument_follows_the_entrys_key`, `the_entrys_own_arguments_come_before_the_command`.
- `installed_terminals_are_tried_by_id_and_the_user_directory_first`, `an_entry_hides_the_same_id_in_a_lower_priority_directory`, `ids_of_entries_in_subdirectories_use_a_dash`, `fallback_respects_exclusions_and_protection`, `show_in_conditions_apply_to_fallback_only`.
- `without_a_usable_home_only_the_setting_and_the_variable_choose`, `a_list_that_cannot_be_read_is_an_error`.
- `terminal_apps_use_the_terminal_setting` also shows the setting beating an installed terminal entry.

### Results
- 850 tests across 69 suites, all passed (24.0s, CachyOS x86-64, rustc 1.99.1).

## [0.1.2.1] - 2026-11-09 18:59 (IST)

A `hyprtoolkit.conf` that writes its colours the way Hyprland's own files do is now read. Still alpha; no API changes.

### Fixed
- **`hyprtoolkit.conf` colours in `0xAARRGGBB` and decimal form were ignored**: `Rgba::parse` knew only `rgb(rrggbb)`, `rgba(rrggbbaa)` and `#hex`, so a file written with `0xFF282a36` had every colour line refused and the theme fell through to the portal, GTK and Kern's own tokens. It now also reads `0xAARRGGBB` (alpha first, all eight digits), `rgb(r,g,b)` and `rgba(r,g,b,a)` (decimal channels 0 to 255, alpha a fraction from 0.0 to 1.0). A number out of range, a sign, an exponent, `nan` or `inf` is refused, never clamped. A bare `#rrggbb` in a `.conf` is still a hyprlang comment.

### Tests
- `parses_argb_hyprtoolkit`: a file written in `0xAARRGGBB` fills every colour and both font families.
- `argb_colour_has_alpha_first`: `0x40ff8000` is red 255, green 128, blue 0, alpha 0x40, in either case of `x`.
- `decimal_colour_forms`: `rgb(r,g,b)` and `rgba(r,g,b,a)` with spaces, with alpha 0, .5, 0.933 and 1 rounded to a byte.
- `malformed_colours_are_refused`: 21 malformed inputs (short or long hex, out-of-range, negative, fractional or missing channels, bad alpha) return nothing.
- `every_notation_in_one_file`: five colour notations in one file parse with nothing ignored.

### Results
- 829 tests across 58 suites, all passed (25.0s, CachyOS x86-64, rustc 1.99.1).

## [0.1.2.0] - 2026-11-09 17:58 (IST)

The Documents walk can reach hidden items when asked. Still alpha; the Rust method's signature changes, so a direct Rust caller of `Kernkraft::documents` must pass the new argument.

### Added
- **`documents` takes `hidden`**: the Documents walk of `kernkraft-tauri` lists dotfiles, dot-folders and everything inside them only when `hidden` is set, as the name search already does. The `documents` command accepts it as an optional field, and a caller that sends none gets the walk it always got, without hidden items.

### Changed
- **`Kernkraft::documents(key, roots, hidden, origin)`** takes the new `hidden` argument before `origin`. Breaking for a direct Rust caller; callers that go through the command are unaffected.

### Tests
- `documents_reach_dotfiles_and_dot_folders_only_when_asked`: a dotfile and a file inside a dot-folder are listed only with the flag, and a hidden file that is not text never is.
- `ipc_documents` covers the command with no `hidden` field and with `hidden` true.

### Results
- 824 tests across 58 suites, all passed (24.0s, CachyOS x86-64, rustc 1.99.1).

## [0.1.1.0] - 2026-11-04 23:46 (IST)

The desktop release: seven new crates, among them the Tauri plugin Kern Desktop 0.1.0.0 is built on, and file operations in `kernkraft-fs` that can be undone. Still alpha, and the API changes below break 0.1.0.2 callers.

### Added
- **`kernkraft-text`**: opens UTF-8 text for editing and saves it atomically with its byte order mark and line endings as they were. A file that could not be saved back byte for byte (not UTF-8, UTF-16, mixed line endings, too large, not writable) opens as a read-only copy that says why, and a save never overwrites such a file.
- **`kernkraft-xdg-apps`**: MIME type lookup from the Shared MIME-info Database (globs, aliases, subclasses, text detection), desktop entries, default applications per the MIME Applications Associations spec, launching through `Exec` lines (files or a URL), and terminal discovery.
- **`kernkraft-thumb`**: thumbnails for PNG, JPEG, WebP, GIF and SVG in the freedesktop thumbnail cache that other file managers share, with failure entries so a broken image is not retried on every view.
- **`kernkraft-bus`**: session and system D-Bus connections that resolve the bus address themselves and only ever open a Unix socket.
- **`kernkraft-theme`**: the system theme from Hyprland's `hyprtoolkit.conf`, the portal's appearance settings, GTK and fontconfig, resolved against Kern's design tokens into CSS custom properties, with derived colours checked for WCAG contrast, and a watcher that reports changes live.
- **`kernkraft-volumes`**: mounted volumes from `/proc/self/mountinfo` with udev labels; mount, unmount and eject through UDisks2; a watcher for mounts and devices that come and go. Each volume carries an identity the actions check, so an action never reaches a different disk that took the same place.
- **`kernkraft-tauri`**: the Tauri 2 plugin (`plugin:kernkraft-tauri|<command>`). Paths cross as `WirePath` (non-UTF-8 names survive) and errors as `WireError` (kind, message, details). File manager commands: listing, create, rename, and copy, move, trash and delete as background operations with progress, cancel and conflict prompts; the trash view; undo and redo; folder watching through inotify; properties. Also text open, check and save, a thumbnail queue, the theme, applications and defaults, the terminal, volumes, user folders, a streamed name search and the Documents walk.
- **`kernkraft-fs` undo journal**: every copy, move, trash, rename and create is recorded with stamps of what it left, and undo or redo refuses, naming the file, when something has changed there since.
- **`kernkraft-fs` `same_filesystem`**: whether a move would be a rename, by device number and mount ID (a bind mount shares the device number but not the mount), so a drop moves on one filesystem and copies across.
- **`kernkraft-fs` `measure`**: totals of size and item counts for a properties view, cancellable.
- **`kernkraft-fs` errors**: `MountPoint`, `MountIdUnavailable`, `Changed`, `Irreversible`, `Partial`, `SourceNotRemoved`, `NothingToUndo`, `NothingToRedo`.

### Changed
- **Every save says what it expects at the path** (`Expect`): the file as it was read (`Unchanged`, by stamp), nothing (`Nothing`, so a new file never replaces one that appeared meanwhile), or `Anything`. `write_atomic`, `write_bytes_atomic` and `kernkraft_pdf::save` take it in place of the optional stamp. Breaking.
- A mount point is never moved: a move or merge of one fails with `FsError::MountPoint` before anything is copied or deleted, at any depth of a merge.
- Restoring from the trash recreates a missing original folder; undoing a trash does not, and fails instead.
- In `kernkraft-tauri`, rename and create are refused with `Busy` while a file operation or an undo runs, and an operation or undo is refused while a rename or create runs; search and the Documents walk never conflict with either.

### Results
- 823 tests across 58 suites, all passed (26.1s, CachyOS x86-64, rustc 1.99.1).

## [0.1.0.2] - 2026-10-18 21:55 (IST)

The fixes for the seven known issues 0.1.0.1 pinned. All eleven tests that shipped red now pass.

### Added
- **`FsError::OwnershipNotKept`**: an atomic save that would change a file's owner or group (the file belongs to another user, or to a group this process is not in) is refused, the file untouched.
- **`FsError::XattrsNotKept`**: names the extended attributes a destination would not take.
- **`OpReport::warnings`**: items a copy or move completed without carrying everything over, today only extended attributes the destination refused.

### Changed
- **Loading a PDF checks its page tree.** A cyclic tree, a page reached twice or a tree nested too deeply is now a `PdfError::Parse` at load, not at the first operation. A page-tree node without `/Type` is given the type ISO 32000 requires, and the file's cross-reference and object streams are dropped on load, since every save writes its own.
- `page_count` counts pages with the same walk as every operation. On a document built by hand whose page tree is malformed it is 0, and every operation reports `PdfError::Parse`.

### Fixed
- A page node without `/Type` is numbered the same way by `page_count`, every page operation and the renderer.
- `extract`, every split and `remove` drop the form fields whose widgets were all on dropped pages, together with their appearances. A field with widgets on kept pages keeps those.
- A load and save that edits nothing writes the same bytes again.
- A rendered page is the requested width and the width times the aspect ratio rounded to the nearest pixel, as Kern Android renders it. The page fills that exact size.
- `parse_ranges` takes page numbers in ASCII digits only, so `+1` is a bad range.
- `.trashinfo` files with space around `=` are read.
- Atomic save keeps the owner, group, extended attributes and POSIX ACLs. Copy and move keep the extended attributes of files and directories, reporting any the destination refuses.

### Results
- 260 tests across 16 suites, all passed (0.23s, CachyOS x86-64, rustc 1.99.1).

## [0.1.0.1] - 2026-10-18 21:33 (IST)

The test release for 0.1.0.0: a round-trip corpus, property tests of every page operation, and edge cases for both crates. No library code changed. Eleven of the new tests fail on purpose: each pins a defect that 0.1.0.2 fixes, and they stay red until then.

### Tests
- **PDF corpus**: ten files, built in code so every expectation follows from how each was made: a classic cross-reference table, a cross-reference stream with object streams, Flate-compressed content, an incremental update, a nested page tree, a page whose contents are an array of streams, an indirect `/Kids` array, an image shared by two pages, an `/Info` dictionary, and the sample from `testdata/`.
- **`kernkraft-pdf` round trip** (`roundtrip`): every corpus file loads with its page count and markers; a save and reload keeps every content object, the trailer's `/Root` and `/Info`, and each page's inherited attributes; an atomic save to disk reads back the same.
- **`kernkraft-pdf` properties** (`properties`): over the whole corpus, an identity reorder changes nothing, a reorder and its inverse restore the document, four quarter turns restore every rotation, a split per page or by ranges merges back to the original, extracting every page keeps it whole, and removing any one page leaves the others. Every result holds no reference to a missing object and survives a save and reload.
- **`kernkraft-pdf` edge cases**: page trees that are cyclic, list a page twice, nest 300 deep or have pages without `/Type`; `/Rotate` given by reference, as a real or negative; malformed page ranges; form fields and an open action that point at dropped pages; untitled, foreign and nested-name-tree bookmarks; merging one document twice and inputs with unparsable versions; empty input and bytes after `%%EOF`; every corpus page rendered at the size its boxes and rotation give.
- **`kernkraft-fs` edge cases**: atomic save into a read-only directory, with setgid bits, of 0 bytes and of 3 MiB, under a non-UTF-8 name, and keeping the group, extended attributes and POSIX ACL; trash round trips of non-UTF-8 names and names holding spaces, `%`, newlines and `#`, restoring into a removed folder, restoring onto a path already taken, an info file whose item is gone, and `.trashinfo` parsing (space around `=`, CRLF, repeated keys, a following group); copying a FIFO, onto a dangling symlink, a read-only tree and hard links; cancelling during the second source; progress that never runs backwards or past its total; moving a symlink; extended attributes through copy; duplicate `user-dirs.dirs` keys; scanning duplicate roots, a file root and a FIFO; staging a directory.

### Known issues
Each item below is pinned by a failing test and fixed in 0.1.0.2.
- A page node without `/Type` is a page to the renderer and to every page operation, but `page_count` leaves it out, so page numbers can name different pages.
- `extract`, and every split built on it, keeps the `/AcroForm` fields of dropped pages, and with them those pages' field appearances.
- A load and save that edits nothing rewrites the file: the cross-reference stream moves to a new object number on every save.
- A rendered page is one pixel taller than the width times the aspect ratio, rounded, whenever the exact height has a fraction (MuPDF rounds outward); Kern Android rounds to the nearest pixel, and the height limit check rounds to nearest too.
- `parse_ranges` accepts `+1` as page 1.
- `.trashinfo` files with space around `=` are reported as malformed.
- Atomic save keeps permission bits but drops the group, extended attributes and POSIX ACLs; copy drops extended attributes.

### Results
- 256 tests across 16 suites: 245 passed, 11 failed, every failure a known issue above (0.14s, CachyOS x86-64, rustc 1.99.1).

## [0.1.0.0] - 2026-10-18 13:39 (IST)

The first alpha: the workspace, a complete `kernkraft-fs` and the page operations of `kernkraft-pdf`.

### Added
- **Workspace and gates**: a Cargo workspace whose CI runs rustfmt, clippy with warnings denied, the test suite, a check that no core crate depends on `tauri` or `jni`, and `cargo deny`, which bans every HTTP, socket and async runtime crate. The version label lives in `VERSION` and reaches Cargo as semver build metadata (`0.1.0+0`).
- **`kernkraft-fs` XDG directories**: base directories per the XDG Base Directory Specification (an empty or relative variable is ignored) and user directories from `user-dirs.dirs`, with English defaults for any it leaves out. An unreadable `user-dirs.dirs` is an error, never a silent fallback.
- **`kernkraft-fs` atomic save**: temp file in the target's directory, fsync, permission bits carried over, rename, directory fsync; symlinks are written through and kept. A `FileStamp` (length, mtime, device, inode, ctime) taken at open makes a save refuse when another program wrote, replaced or deleted the file in the meantime. Any failure leaves the target and its directory untouched.
- **`kernkraft-fs` trash**: FreeDesktop Trash 1.0, with the home trash, a mount's shared `.Trash/$uid` and `.Trash-$uid`; list, restore and purge. Items are only ever renamed into a trash, never copied across devices. Listing reports each info file it cannot use. Restore never replaces a file at the original path.
- **`kernkraft-fs` file operations**: create, rename (never replacing anything), permanent delete (never following a symlink), and bulk copy and move with Skip, Replace and Keep Both conflict handling, byte progress and cancel. A copied file is never seen half-written, a folder cannot be placed inside itself, and a move across devices deletes a source only after its copy is complete.
- **`kernkraft-fs` scanning and staging**: sorted directory listing, a depth-limited scan that follows directory symlinks and ends on link loops, and a private `0700` staging cache for temporary copies of documents, swept on open.
- **`kernkraft-pdf` foundation**: load from a path or bytes (encrypted files, files with no pages and malformed files are typed errors; a parser panic is caught), atomic save with external-change detection, strict page-range parsing (out of range is an error, never clamped), and page-tree flattening that keeps every inherited `Resources`, `MediaBox`, `CropBox` and `Rotate`.
- **`kernkraft-pdf` page operations**: extract, split by ranges, per page and by bookmarks (named destinations included), merge, rotate, reorder and remove. Pages keep their inherited attributes through every operation, and pages left out of a result take none of their content with them. Merge, extract and split do not carry bookmarks into their result; remove keeps the outline.
- **`kernkraft-pdf` rendering** (`render` feature): MuPDF renders a page to a requested width as opaque RGBA8; `Renderer` keeps a document open for many pages.

### Results
- 190 tests across 14 suites, all passed (0.1 s warm, CachyOS x86-64, rustc 1.99.1).
