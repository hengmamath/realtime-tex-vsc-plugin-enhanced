# Changelog

## 0.1.23

- Resolve alternate capitalizations of a source file to the same editor buffer on case-insensitive volumes.
- Capture tracked TeX text when export is requested. Publish completed PDFs atomically and preserve the previous file on compilation errors.
- Refresh references and link targets after moving labels between rows or list items and after moving equation numbering controls.
- Avoid recompiling unrelated drafts for standalone papers using bm or cleveref. Keep multi-cursor typing live in long proofs.
- Align reference links and reverse source navigation with rotated PDF pages, including pdflscape. Preserve forward history on no-op page jumps.
- Support explicit shared TeX chapters one directory above the main file without mirroring the parent directory.
- Bundle the matching live.29 engine and runtime.

## 0.1.22

- Sync unsaved subfiles before preview and PDF export when document classes, packages or indirect input commands can load them.
- Allow a live typeset of a multi-page proof to finish during continuous typing. Forward queued edits in order on completion, after a bounded wait or immediately before export and navigation.
- Clear obsolete reference and citation numbers from live previews when labels are removed or renamed, including the last label. Update the bundled engine and matching runtime to live.28.
- Keep the latest valid paragraph visible while a replacement waits for fonts.

## 0.1.21

- Allow a guarded live retry after a successful full compile of a corrected paragraph, even after three previous failures.
- Keep independent prose live while ordinary references settle. Coalesce background corrections on slow documents while retaining the existing maximum wait.
- Ignore unrelated TeX buffers when the main file is self-contained. Restore project tracking when a possible input appears.
- Send only changed paragraph positions to the preview when paragraph IDs and order are stable.

## 0.1.20

- Restore live editing for a corrected paragraph or proof after a successful full compile. Units that still redefine a global command continue to use full compilation.

## 0.1.19

- Match native DeviceCMYK preview colors to the bundled PDF.js renderer, including named colors and colored citations, without changing live rendering or PDF export.

## 0.1.18

- Keep live editing after display math followed by a subsection without a blank line.
- Replay pending run-in headings and following theorem/proof blocks together with verified layout fidelity.
- Preserve existing layout-fidelity and placement-clearance checks.

## 0.1.17

- Bind PDF fallback and restored previews to the immutable PDF snapshot of the accepted layout, retaining it through pending and failed compiles.
- Align PDF fallback links and destinations with rotated and cropped pages while preserving native and live preview coordinates.
- Keep reading history and forward navigation intact when an internal link does not move the preview.
- Automatically clean default build caches only after 30 days without use. Protect open sessions, running engines, custom build locations and source files; give legacy caches and crashed sessions a full retention period before removal.
- Retain source navigation, live rendering, snapshot generation and the complete paired engine `0.0.5+live.24`.

## 0.1.16

- Keep stretched proof spacing stable while typing ordinary glyphs with different ink heights or descenders. Preserve current baselines when the changed rows fit without adding overlap, including after stale layouts; retain full-layout correction and clearance checks.
- Keep the last safe preview when an obsolete full compile would collide with newer live text. Validate all retained overlays together and serialize final live/layout publication.
- Bundle enhanced engine `0.0.5+live.24` with its complete matching Lua/TeX support.

## 0.1.15

- Keep proof and theorem text live around nested figures and tables. Retain page-placed float pixels during live edits and refresh captions, numbering and figure contents with the full compile.
- Bundle enhanced engine `0.0.5+live.23` with its complete matching Lua/TeX support.

## 0.1.14

- Open HTTP and HTTPS links from `\href` and `\url` in the default browser. Retarget links as edits appear in the live preview and retain document reference jumps and reading history.
- Reuse font and image information for unchanged pages. Decode figures near the viewport so PDF fallback opens without loading distant figures.
- Keep captured line spacing during live edits that preserve row geometry. The full compile still corrects changes to the layout.
- Bundle enhanced engine `0.0.5+live.22` with its complete matching Lua/TeX support.

## 0.1.13

- Keep captured page spacing during live edits when every row's count, height and depth still match. Preserve current glyphs and horizontal placement, and retain full-layout correction for spacing, geometry and semantic changes. Use the same conservative placement rule when newer live text survives a stale layout.
- Bundle enhanced engine `0.0.5+live.21` with its complete matching Lua/TeX support.

## 0.1.12

- Drag to select preview text and copy it with **Cmd+C**, including live paragraph updates and selections across pages. Keep native drawing, clickable formula links and double-click source navigation.
- Bundle enhanced engine `0.0.5+live.20` with its matching Lua/TeX support. Upgrade `lopdf` to `0.42.0` (RUSTSEC-2026-0187), apply a five-minute default timeout to each background and export LuaLaTeX run, and reject edits that split a UTF-8 character before changing the source.
- Store offset checkpoints every 256 UTF-16 code units instead of 4096 to speed up gutter lookups in long files. Keep reverse lookups on valid character boundaries when a checkpoint splits a surrogate pair.
- Encode common page glyphs in batches and reduce JSON capture work with an explicit output cursor and a per-call string-escape cache. Preserve output bytes and source anchors.
- Deliver the first intermediate layout as soon as it is ready when another convergence pass is needed. Continue to throttle later intermediate updates and discard stale results.

## 0.1.11

- Refresh image-page PDF fallbacks after successful full compiles even when image dimensions and display-list hashes are unchanged; failed or stale passes retain the last good background.
- Reject unreadable PDF files left by aborted LaTeX exports and preserve the last valid export; readable PDFs with nonfatal errors remain available with warnings.
- Preserve TikZ labels outside explicit bounding boxes by drawing those pictures fully instead of cropping a cached PDF region.
- Synchronize clean editor buffers when BOM or mixed line-ending normalization changes their bytes, so later edits and PDF exports match the editor. Resolve and track `newclude` starred includes for main-file selection, source navigation and edits.
- Keep safe local updates when they still beat a full compile, even above the 50 ms soft target. Use bounded clean cost observations, three consecutive no-benefit observations and one idle recovery trial after a one-second cooldown; preserve deferral across unrelated layouts.
- Request a coalesced full correction for changed row height, depth or spacing, paragraph boundaries, labels, citations, index entries and equation tags. Require fresh capture for newly introduced unverified commands; keep dependent units waiting when semantic context is uncertain.
- Serve the newest runnable edit before warm-up work while preserving new-paragraph anchor dependencies. Record obsolete work's cost while retaining latest-source and context checks before delivery.
- Stop an obsolete preview's reference convergence after its completed pass. PDF exports keep their captured snapshot and full convergence; unfinished-input waiting, layout fidelity and error recovery remain in place.
- Keep missing TeX inputs absent and remove closed deleted files from engine buffers; open unsaved editors remain authoritative. Deleted inputs now fail full layouts and PDF exports instead of silently reusing old or empty content.
- Reanchor retained live row geometry after stale layouts, so independent pages stay live while overlapping rows still wait for a full correction.
- Observe PDF export completion before its acknowledgement, including same-turn notifications, concurrent jobs and engine shutdown.
- Skip the unused cold snapshot in warm passes. Preserve both warm slots, content-based resource refresh and independent cold export snapshots.
- Prune confirmed source-navigation history and search only relevant revisions. Retain old overlay mappings and pending/failed edit guards.
- Decode figures on demand and bound idle decoded pixels to 64 MiB and 32 entries. Keep visible/preloaded figures at full resolution, allowing their working set to exceed that budget until it leaves view.
- Align regressions with safe live geometry and required full correction; keep native rendering, scoped colors, formula links, reading history and PDF fallback checks.
- Add synthetic writing regressions for real editor input and undo, theorem/proof/macro combinations, BibTeX and Biber updates, chapter lifecycle, Git checkout and project relocation. Check actual preview pixels and current PDF exports in isolated VS Code.
- Bundle enhanced engine `0.0.5+live.16` with matching support, preserving the Lua `everypar` state repair from the previous local candidate.

## 0.1.10

- Keep the last good preview while URL/link arguments and standard text/math command arguments are still being typed; completing them resumes live editing without consuming crash retries.
- Fix the engine crash caused by Unicode characters after inline verbatim commands, and preserve literal percent signs in URLs.
- Keep nested math inside standard text font commands (`\textnormal`, `\textsf`, `\texttt`, and related wrappers) eligible for live editing.
- Bundle enhanced engine `0.0.5+live.12` with matching support and synthetic typing/recovery regressions.

## 0.1.9

- Support captured run-in subsection styles by updating each heading and its complete first paragraph together, including next-line prose and intervening blank lines. Verify live output against the full layout before enabling it.
- Learn heading styles only from current captures, preserve unchanged source IDs, and restore the live server's deferred-heading state between requests. Keep a preceding run-in paragraph's rows when a new heading is inserted before its blank-line terminator; allow vertical blank lines before the first body paragraph.
- Bundle enhanced engine `0.0.5+live.11` with matching support and add synthetic amsart regressions for existing and newly inserted run-in headings.

## 0.1.8

- Restore live editing for subsection headings followed by prose on the same source line, including prose continued on later source lines. Keep the complete heading and body in one verified live unit instead of sending every keystroke to a full compile.
- Wait for an inserted heading to receive a real placement before drawing new paragraphs beneath it. Preserve in-flight new paragraphs across stale layouts, rebasing against their current captured anchors.
- Bundle enhanced engine `0.0.5+live.10` with matching support. Cover a synthetic article of more than twenty pages, safe placement before the first heading compile, and same-line subsection editing in isolated VS Code.

## 0.1.7

- Prevent stale offscreen canvas sizes from adding empty horizontal scroll space after zooming or resizing. Preserve native rendering, normal enlarged-page scrolling and formula navigation; cover every zoom step and fit-width resizing in the real VS Code suite.

## 0.1.6

- Keep a completed preview settled when the live engine starts after its full compile. Preserve pending status for actual scheduled compiles, including preamble recovery, and cover both event orders with a deterministic Session regression.
- Restore source-to-preview navigation for single and multiline formulas, including `align`, nested `aligned`/`split`, `multline`, `gather` and `$$`. Source double-clicks also accept operators and indentation. Resolve common logical formula rows from captured source ranges, including nested rows, continued source lines and multiple rows on one source line. Verify captured source revisions and retain block navigation when provenance is uncertain; keep reverse selection conservative.
- Bundle enhanced engine `0.0.5+live.9` and its matching support: math glyphs retain non-drawing source anchors and exact row ranges, including formulas without spacing. Add real-engine and native VS Code mouse/context-menu regressions for row targets, live row insertion/deletion and undo.

- Match custom build directories at path boundaries, so sibling TeX files and PDF figures with the same name prefix keep syncing while actual build outputs remain ignored.
- Keep document-close and file-watcher reads in one per-file order, including discarded edits and immediate reopen. A stale read cannot replace newer engine text or leave an obsolete editor shadow.
- Keep the PDF parser worker shared independently of individual documents, so cleaning up one PDF cannot reject another open or interrupt an existing document.
- Recognize absolute `\import` directories when choosing between main files, while keeping exact path matching for chapters with the same name.
- Focus the real VS Code test window before native undo commands and require a visible preview before pixel assertions, alongside the test-only Chromium occlusion flag. Retain strict PDF color checks, held-frame outline checks, and delayed-visibility and reset-before-frame regressions without changing production rendering.
- Keep external source-file updates in watcher event order: a late disk read cannot replace a newer result, even when the newer read fails. Preserve editor-buffer priority and independent updates to different files.
- Skip workspace file enumeration when the active file or its resolved `% !TEX root` chain already identifies the main document. Keep unsaved-buffer priority and the existing chapter fallback selection.
- Cold compiles, preloaded body passes and PDF exports now remove deleted snapshot inputs and refresh changed content even when size and timestamps are unchanged or older. Preserve unsaved text, generated Lua inputs, auxiliary files and standby working directories; compare large assets in bounded chunks and retain input ownership after interrupted copies.

- Add a resizable, collapsible document-outline sidebar from compiled PDF bookmarks, with page numbers, current-section highlighting and jumps through the existing reading history. Keep sidebar preferences per document, preserve reading position as it opens or closes, and use an overlay in narrow panels. No source parsing or personal bookmarks are required.
- Compact the preview toolbar: use the **◎ ▾** Source to preview menu, add back/forward buttons and a clickable page counter for page jumps, keep whole-document recompile as **↻**, and place engine restart, LaTeX log and main-file selection under **⋯**.
- Keep formula destinations available when an unrelated live edit redraws nearby content. Hyperref anchors carry no ink and may sit above their formulas; pixel clearing no longer removes them. Replaced rows still discard obsolete targets, live targets retain priority, and genuinely unresolved links suggest recompiling instead of claiming a layout update is in progress.
- Redraw every background page hidden by a live overlay when a layout moves or removes it, including cross-page paragraphs that were shortened or deleted. Restore their content and reference hit areas together.
- Keep the previous PDF canvas and its reference hit areas together while the matching new PDF opens. Missing or failed PDFs cannot reuse an older layout's pixels; obsolete opens remain cancelled across newer layouts and document switches.
- Apply the same graphics transforms to reference hit areas and destination points as to their painted text, including scaling, rotation, nested transforms and live row movement.

## 0.1.4

- Report preamble failures after a successful layout correctly: warm and cold compiles discard previous output artifacts before starting, and a warm engine must confirm preamble readiness before receiving its body. Keep the previous preview on failure, publish the failing LaTeX log, and recover a fresh layout and live editing automatically after correction. Keep body edits on the background path until the current preamble has a matching successful layout. Ignore obsolete startup results and reap failed startup processes. Remove the failed-preamble recovery test skip from both the suite and CI, and verify the complete scenario against source and the packaged installer.

- Recognize incomplete standard math arguments and delimiter pairs before live typesetting: unmatched `\left`/`\right`, missing fraction arguments and dangling scripts keep the previous result while being typed; completing them resumes live updates. Preserve valid unbraced arguments, custom macros, scoped delimiters and genuine TeX error recovery.
- Isolate live engine failures by source content. Unchanged failed content stays on full compiles; corrected content can retry on a fresh server after a one-second cooldown, with at most three live/probe failures per paragraph and preamble. Successful edits do not reset this failure limit. Failures from superseded requests do not discard queued fixes or attach stale errors to them. A failed probe snapshot is tracked separately from the current edit, and font prewarming remains available without crash loops.
- Bundle enhanced engine `0.0.5+live.6`. A formula, environment or brace still being typed (an unclosed or mismatched `$`, `\[`, `\begin{…}`, `{`) keeps its paragraph's last picture and no longer starts a full compile on each pause; closing it is typeset live at once, and only a structure left unfinished (or a live TeX error left in place) for two seconds is compiled and reported as TeX sees it.
- Run full compiles in typing pauses, never more than two seconds after one is needed, instead of back to back while typing continues elsewhere. A paragraph whose error a full compile reported is rechecked by the engine once it compiles cleanly; the extension's whole-document recompile one second after every edit while any error was listed is removed.
- Match math delimiters to their openers: converting `$…$` to `\[…\]` no longer restarts the live engine (with amsmath, `\[ … $` left the server's grouping out of step) and quarantines the paragraph. A paragraph verified live stays verified when a full compile caught it unfinished, or with a TeX error the live engine reported too, so fixing it is live at once; the probe no longer compiles an unfinished snapshot, and known failed content stays off the live engine even on a borrowed context.
- Typing `\begin{equation}` before its `\end` no longer hides and re-creates every paragraph after it. Deleting a paragraph removes its old picture at once instead of after the next full compile, and merged paragraphs are no longer drawn twice meanwhile. A second blank line added or removed between paragraphs, or Enter next to a setup line, starts no compile or engine restart.
- Live error results no longer carry TeX's error recovery as a display list; live errors are listed at their own file and line, and one paragraph's clean update no longer hides another paragraph's live error. The status pill returns from "Updating layout…" when a formula left open is closed live. The gutter keeps its span list in step with edits instead of fetching every span after each pause.
- Add a node-only keystroke benchmark (`npm run bench:math-typing`) that replays synthetic math typing against the real engine and Session.
- Fix lifecycle gaps: an export no longer leaves its progress notification open forever when the engine stops first; a closed file reverted externally is sent again; regenerated figures are reloaded by an open preview; switching documents frees decoded figures, and a late figure decode can no longer replace a newer one.
- Remove leftovers: the Windows/Git Bash task runner and its E2E step, unused setup exports, the unreachable legacy `texlive.env` import, constant engine-source fields, unused preview members and message fields, the test-only copy of the PDF fallback rule (now tested through delivery), the no-op X11 screenshot plumbing in the E2E suite and CI, and duplicate status emits and `setContext` calls per keystroke. Check Setup verifies the bundle once instead of twice.
- Ship third-party notices for pdf.js and opentype.js. Show Mac shortcuts (Cmd+Alt) in hints; the palette's "Verify Bundled rtex Engine" now runs the full verification; settings descriptions drop the Windows example and link the live editing guide.
- Use only the verified bundled enhanced engine and its complete matching support. Ignore legacy external-engine paths, remove the original-engine compatibility overlays and their tests, and retain TeX Live selection separately.
- Choose Single click, Double click (default), or Off for source-to-preview navigation from the Follow cursor menu. Source clicks use the same target highlight as Show Cursor Position in Preview; keyboard movement and typing leave the reading position alone. Retain an existing disabled legacy follow preference until a new mode is chosen.
- Locate source-to-preview jumps from captured visible source anchors, including REV, long proofs with comments, included files and live edits. Follow the current rendered rows and rebase their source lines after edits and undo instead of estimating a position through the whole proof.
- Draw supported static OpenType/TrueType glyphs through native browser fonts, using TeX's exact glyph IDs and positions. Prepare the private glyph mapping once per font and reuse it for live edits, including newly introduced characters.
- Keep Type1 drawing and PDF fallback; wait only for the affected page's fonts, release fonts on preview reset, and avoid constructing outline paths when native text is ready.
- Batch at most 64 adjacent OpenType glyphs only when their original advances agree with TeX's positions. Explicit spacing, color, font, baseline and expansion changes end a batch.
- Static standalone CFF OpenType and TrueType fonts use the new path. Variable fonts, font collections and color fonts retain compatibility handling; `cmgraded` math fonts with missing map entries still require PDF fallback.

## 0.1.3

- Refine Preview double-clicks within the source line already confirmed by the engine: ordinary text can land on the clicked word, and supported math can select its formula or a source fragment. When a single display is anchored to its closing delimiter, a fresh, bounded, structurally matched formula range can be selected.
- Keep the existing line destination when text or formula matching is ambiguous, unsupported, or stale. Custom macro expansion is outside the refinement scope.
- Compute refinement only on navigation, with bounded local source context; preserve the bundled `0.0.5+live.3` engine, enhanced drawing, and live-update path.

## 0.1.2

- Use source positions carried by the actual rendered rows for Preview double-click navigation, including live proof and REV updates and text from included files.
- Keep source lines aligned after edits, deletion and undo; preserve each live result's source snapshot and refresh unchanged background source metadata without redrawing identical pages.
- Stop guessing through a whole proof when the paired engine cannot confirm the clicked source location. Source navigation is line-based; complex formulas and macro-generated content can still have limited precision.
- Bundle the matching `0.0.5+live.3` engine and runtime. Production source mapping uses direct metadata without diagnostic sidecar logs, while enhanced drawing, colors, links and live updates remain intact.
- Harden the opt-in source-anchor experiment: record nested and repeated inline input filenames, match fresh live anchor records to their complete compiled result, and reject stale or ambiguous evidence.
- Add strict synthetic file-and-line acceptance checks with explicitly named current limitations. The diagnostic sidecar experiment remains disabled by default; production navigation uses direct metadata.

## 0.1.1

- Show page canvases with exactly their own device pixels at every zoom and screen scale, avoiding resampling that softens text and formulas.
- Recompute page geometry when Fit width and screen scale change together, even if the canvas keeps the same backing pixels; keep pages and formula links aligned after live edits.
- Keep a paragraph's last good result on screen while a live compile reports a TeX error, and resume live updates when the error is corrected.
- Recover from math that ends inside `\left` without restarting the live engine or leaving the paragraph on the full compile path.
- Avoid republishing unchanged diagnostics on each live update.
- Explain crash quarantine correctly and stop the first-compile status timer when its session is disposed.
- Retain the original paragraph-based reverse sync. The experimental word-matching implementation was withdrawn after incorrect source jumps and is not included in this version.

### Known limitation

- Reverse sync remains approximate within a paragraph or proof. Long proofs with large commented sections can still jump to an incorrect source line, including a comment. Accurate source mapping remains unresolved.

## 0.1.0

- First independently maintained Realtime TeX Enhanced release, with its own extension identity.
- Bundle enhanced rtex 0.0.5+live.2 and all matching TeX/Lua support files for Apple Silicon Mac; use the verified pair by default on a fresh installation.
- Remove upstream engine downloads, automatic update checks, source pulls and installer-script downloads. Engine updates ship only with a new enhanced VSIX.
- Preserve the full enhanced Rust/Lua engine source, dependency lockfile, provenance, tests and local build instructions.
- Retain enhanced native text clarity, scoped colors, visible scrollbars, live proof updates, direct formula links, reading history, asynchronous delivery and toolbar resize fixes from native.12.
- Keep documents, previews, screenshots and local temporary builds out of source control and extension packages.

## 0.0.2-native.12

- Let the preview toolbar shrink back to its natural height after the panel widens, keeping its minimum height separate from the measured page offset.
- Fit controls using their actual rows at any UI font size, and refit when status text, page numbers, or control visibility changes.
- Batch toolbar measurements per animation frame and avoid repeated text writes, keeping resize observers idle once the layout settles.

## 0.0.2-native.11

- Prepare live paragraphs independently of background layout resources and PDF reads, so compatible live updates no longer wait behind unrelated background work.
- Coalesce superseded updates for the same paragraph, merge pending page changes safely, and retain current live text when an older background task completes.
- Cancel obsolete PDF reads and guard asynchronous resources across preview reset, paper changes, and disposal.
- Preserve placement dependencies, enhanced native drawing, sharp background caches, colors, and reference navigation.

## 0.0.2-native.10

- Reuse unchanged page backgrounds at their original device resolution while drawing live edits, with a bounded raster cache and reusable composition buffer.
- Repaint only pages whose content, geometry, or used resources changed; ordinary text pages no longer repaint when a background PDF finishes loading.
- Load fonts and images from actual display-list usage so unused virtual-font descriptors do not trigger unnecessary full-PDF transfers.
- Treat the engine's document-wide PDF path as availability information; reload only when a changed page needs it, while retaining fallback for genuinely missing glyphs and unreadable fonts.
- Preserve enhanced native text, revision colors, live updates, genuine PDF fallback, and direct reference navigation.

## 0.0.2-native.9

- Follow reference links on the first click without the previous 350 ms double-click delay.
- Prevent a rapid second click from accidentally following a different link after the page moves.
- Keep Cmd/Ctrl-click source navigation, normal-text double-click source navigation, and Cmd+[ / Cmd+] reading history.

## 0.0.2-native.8

- Use Cmd+[ and Cmd+] for preview reading history on macOS, replacing its Cmd+Left/Right shortcuts.
- Retain direct reference jumps, enhanced text clarity and live updates.

## 0.0.2-native.7

- Jump directly to references without scrolling or highlight fade animations.
- Keep a separate reading history inside the preview: Cmd+Left returns to the previous reading position and Cmd+Right goes forward (Alt+Left/Right on other platforms).
- Scope navigation commands to the active Realtime TeX preview and preserve editor navigation elsewhere.
- Retain enhanced text clarity, revision colors, live proof updates and reference targets.

## 0.0.2-native.6

- Keep proofs wrapped in transparent revision-color environments eligible for live editing, including multi-paragraph scopes.
- Separate appendix sections and proofs into independent live units instead of grouping the whole appendix together.
- Make internal references clickable in the preview using link regions and named destinations from LuaTeX; update regions with live overlays and highlight the target.
- Clear temporary engine-error gutter markers when the next layout recovers.
- Keep enhanced native text drawing, scoped colors, visible scrollbars and the layout-fidelity safety checks.

## 0.0.2-native.5

- Keep paragraphs containing document references eligible for live updates when their captured reference context can be replayed safely.
- Clear removed mathtools reference markers before replay so cached fast-path state cannot leak between paragraphs.
- Use the paired engine and support fixes from the session build directory only for the recognized macOS arm64 release, with checksum guards and original-engine fallback.
- Retain enhanced text rendering, scoped colors and the visible preview scrollbar.

## 0.0.2-native.4

- Make the preview scrollbar wider, opaque and easier to see in light and dark themes.
- Keep a visible vertical track while a document is open, with a larger minimum thumb and clear hover/drag feedback.

## 0.0.2-native.3

- Preserve scoped colors across paragraphs, formulas, nested color changes, and page breaks in the live display list.
- Load the color fix from a session-local support tree for the supported rtex engine, while retaining enhanced native text drawing and live paragraph updates.

## 0.0.2-native.2

- Always use enhanced native text drawing for supported Type1 fonts, including live paragraph updates.
- Remove the rendering comparison buttons and test label. Previous comparison selections no longer affect rendering.
- Keep existing font fallbacks, zoom, navigation, and PDF export behavior.

## 0.0.1

First release.

- Live preview that re-typesets the edited paragraph through rtex's fast path and installs background layouts as they arrive.
- Native display-list renderer for OpenType/TrueType fonts (glyph indices) and Type1/TFM fonts (through `pdftex.map`), with colors, rules, images and graphicx transforms. Pages it cannot draw exactly fall back to the background PDF, rendered by pdf.js.
- Live markers next to the line numbers: a solid green bar beside the parts that update live as you type, a dotted amber bar beside the parts that wait for the full compile, with the reason on hover (`realtimeTex.editor.liveMarkers`).
- **Install rtex** downloads the prebuilt engine of the latest realtime-tex release (v0.0.2 and later) for Linux (x86_64, arm64), macOS (arm64, x86_64) or Windows (x86_64), checks its SHA-256 and unpacks it into the extension's storage; no Rust needed. **Install rtex (Build from Source)** still builds realtime-tex `main` with `cargo`, and `realtimeTex.installFrom` picks the default. Updates follow the way the rtex in use was installed (a newer release, or new commits on `main`). **Install TeX Live** downloads realtime-tex's installer script instead of cloning the repository.
- `realtimeTex.engine.fastBudgetMs` defaults to 50 ms, rtex's own default since 0.0.2.
- Windows support (realtime-tex `3741920`): the preview runs rtex natively on Windows. **Install rtex** and **Install TeX Live** run their scripts in Git Bash, the managed binary is `rtex.exe`, and lualatex is found as `lualatex.exe`. CI runs the integration suite on Linux, macOS and Windows.
- Two-way navigation: the preview follows the cursor, and a double-click in the preview jumps to the source.
- LaTeX errors and warnings in the Problems panel; a status pill and status bar entry that explain what the engine is doing.
- Export PDF, recompile, restart and stop commands; automatic main-file detection.
- Guided setup: walkthrough, **Check Setup**, one-click **Install rtex** (build from source) and an optional minimal TeX Live install.
- A first compile that fails or takes long explains itself (with the LaTeX log one click away) instead of waiting silently.
- Keep rtex up to date: **Update rtex Engine** pulls the latest realtime-tex, rebuilds it and restarts the engine; the `realtimeTex.updateCheck` setting (`notify` / `auto` / `off`) checks once a day.
- Follows realtime-tex `e5cab6a`: a full compile that produces no pages (`compile: Failed`) keeps the previous pages on screen with a banner (before the first layout it explains the failure); paragraphs rtex reports as `removed` are cleared; TikZ pictures reused from the picture cache are drawn from the PDF; new routing reasons are explained in plain words.
- Engine settings: `realtimeTex.engine.eligibility`, `realtimeTex.engine.fastBudgetMs`, `realtimeTex.engine.pictureCache` (passed to `rtex serve` only when changed, so older rtex builds still start); changing them restarts the engine.
- Removed the workaround for projects with subfolders: rtex creates them itself since `e324bef` (update rtex with **Update rtex Engine**).
- Debugging: `realtimeTex.debug.enabled` (and `realtimeTex.debug.directory`) makes rtex save a bundle for every live-engine failure; the extension announces each bundle with **Reveal Bundle** / **Copy Path**. **Open Debug Folder** opens the folder.
