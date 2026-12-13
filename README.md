# Realtime TeX Enhanced

[中文安装说明](README.zh-CN.md)

An independently maintained fork of [Henry Yang’s Realtime TeX VS Code extension](https://github.com/HenryXiaoYang/realtime-tex-vsc-plugin), with sharper native text and formula rendering, scoped revision colors, responsive live delivery, and direct internal reference navigation.

**Supported platform: Apple Silicon Mac (M series) only.** The matching enhanced `rtex 0.0.5+live.29` executable and complete Lua/TeX support are included in the VSIX. Engine updates are delivered only with a tested enhanced extension release. This extension does not check, download, clone or pull upstream engine updates.

## Install

1. Install desktop VS Code and LuaLaTeX with your document’s packages. TeX Live 2026+ is recommended; the release also has local regression coverage on TeX Live 2025. [MacTeX](https://www.tug.org/mactex/) supplies a full TeX environment. The VSIX includes the live engine, not the TeX distribution.
2. Disable the original **Realtime TeX** extension (`henryxiaoyang.realtime-tex`) if installed. The enhanced fork retains existing `realtimeTex.*` settings and shortcuts, so only one variant may be enabled.
3. Download the `.vsix` from this repository’s [Releases](https://github.com/hengmamath/realtime-tex-vsc-plugin-enhanced/releases).
4. In VS Code, open Extensions → `…` → **Install from VSIX…**, select the file, then reload the window if prompted.
5. Open a `.tex` file and run **Realtime TeX Enhanced: Open Live Preview to the Side** (`Cmd+Alt+V`). Run **Check Setup** if LuaLaTeX is not found. On a normal MacTeX install the binary folder is `/Library/TeX/texbin`.

The extension always uses the verified bundled engine and its matching support files. Legacy `realtimeTex.serverPath` and `realtimeTex.texDir` settings are retained for migration but ignored; no external rtex executable or support tree is loaded. Use `realtimeTex.texliveBin` if you need to select the LuaLaTeX installation.

No Rust, Git or separate rtex installation is required to use the released VSIX. Intel Mac, Windows and Linux need separately built and tested enhanced runtimes; they are not supported by this release.

## Included enhancements

- Sharper native Type1 and supported static OpenType/TrueType text and formula rendering, enabled by default with no comparison switch. Font preparation is reused across live edits.
- Revision colors preserved across paragraphs, lists, formulas, nested scopes and page breaks.
- Live editing of supported proofs containing references, `showonlyrefs`, revision wrappers and appendix structures.
- Click equation references to jump immediately. The **← / →** toolbar buttons move back and forward within preview history; `Cmd+[` and `Cmd+]` do the same. Click the **page counter** (for example, `28 / 49`) to enter a page number and jump there.
- Drag over preview text and press **Cmd+C** to copy it, including text in live paragraph updates.
- Open **Document outline** from the preview toolbar to browse the compiled chapter and section tree, with page numbers and the current section highlighted. Click a heading to jump using the same destinations as document references; **← / →** returns to your reading position. Resize the sidebar or collapse branches; each document remembers these preferences locally. In a narrow panel it opens over the page and closes after a jump. The outline refreshes after a full layout, while body edits remain live.
- Latest compatible paragraph edits are delivered without waiting for unrelated background resources. Reusable high-resolution backgrounds avoid unnecessary redraws.
- A more visible scrollbar and a toolbar that recovers its natural height after narrowing and widening the panel.
- Existing PDF fallback, source navigation and export remain available.
- The compact **◎ ▾** menu (**Source to preview**) offers **Single click**, **Double click** (default), and **Off**. Source clicks reveal and highlight their preview line, using the same highlight as **Show Cursor Position in Preview** (`Cmd+Alt+J`). Keyboard movement and typing do not move the preview. Set `realtimeTex.followCursor` to `singleClick`, `doubleClick`, or `off`; existing `realtimeTex.syncCursor=false` remains off until a mode is explicitly chosen.
- The **↻** toolbar button recompiles the whole document to refresh references and page layout while keeping the engine running. **⋯** contains **Restart engine** for recovery, **Open LaTeX log**, and **Choose main file…**. **Export PDF** remains directly available.
- Source navigation covers single displays and multiline `align`, nested `aligned`/`split`, `multline` and `gather` formulas. Double-click text, symbols or indentation, or use the context-menu command, to reveal the corresponding logical formula row. Source lines belonging to one logical row share its target; uncertain or macro-generated rows retain formula-block navigation.
- Preview double-clicks use captured source-file and line positions, including live proof/REV updates and included files. Insertions, deletions and undo keep the source map aligned. Double-clicks additionally refine ordinary text to a word and supported math to a formula or source fragment within the confirmed line. A single display anchored to its closing delimiter can select the corresponding formula range when its boundaries and source snapshot are confirmed. Ambiguous or stale matches keep the reliable line destination; custom macro expansion and universal symbol-level accuracy are outside this refinement.

A first full compile is still needed. Preamble changes, structural changes, complex graphics and content that cannot be safely replayed can require a background full compile. These checks preserve layout fidelity; the extension does not promise every edit is instantaneous.

## Shared chapters and PDF export

In a trusted workspace, the main file can load a shared chapter with a literal path such as `\input{../parts/unit}`. This supports regular `.tex` files one level up, without following symlinks or copying the parent directory.

**Export PDF** uses the tracked TeX text as it was when you requested the export. Edits made while it runs belong to your next export. Images and other resources read from disk can still change before compilation. A LaTeX error leaves an existing PDF untouched.

## Update and rollback

Install a newer enhanced VSIX from this repository to update the extension and its matched engine together. Keep the previous installer to roll back. Legacy `installFrom=release/source` and `updateCheck=notify/auto` preferences do not download or update an engine in this fork. **Verify Bundled rtex Engine** verifies the packaged runtime rather than following upstream.

## Source, build and tests

The repository preserves both the extension source and the enhanced engine source:

- `src/`, `webview/`, `media/`: extension and preview.
- `vendor/engine/`: complete development source for the paired enhanced Rust/Lua engine, dependency lockfile, tests and source inventory.
- `resources/rtex-engine/`: released Apple Silicon executable, original enhancement patch, manifest and license.
- `resources/rtex-runtime/`: full matching runtime support tree and per-file checksums.
- `test/`: synthetic extension and live-engine regression fixtures.

With Node.js 22+:

```sh
npm ci
npm run verify:engine
npm run typecheck
npm test
npm run package
```

On a supported Apple Silicon Mac with LuaLaTeX available, run all packaged-runtime regressions:

```sh
RTEX_TEST_BUNDLED=1 RTEX_TEST_TEXLIVE_BIN=/Library/TeX/texbin npm test
RTEX_E2E_TEXLIVE_BIN=/Library/TeX/texbin npm run test:e2e
```

The first command also runs color, proof, formula-link and latest-edit delivery tests against the actual bundled engine. The E2E suite starts an isolated VS Code profile with synthetic documents and verifies that stale engine-path settings cannot override the bundled pair. To test an extracted installer, set `RTEX_E2E_EXTENSION_PATH` to its `extension/` directory.

To rebuild the engine, install Rust/Cargo and run `npm run build:engine`. This builds the source already stored here using `Cargo.lock`; it never pulls a new upstream checkout or replaces the released binary automatically. Cargo downloads may be needed for locked dependencies. See [engine maintenance instructions](vendor/engine/README.enhanced.md) before publishing an engine change. A rebuild may differ byte-for-byte with toolchain/platform changes.

On every push to `main` and every pull request, CI verifies the source/runtime pair, typechecks, runs the unit tests and packages the extension on Linux. A `v` tag matching `package.json` (or a manual run) adds an Apple Silicon job: the locked engine build, the Rust unit tests, the real bundled-engine regressions and the isolated VS Code suite against the packaged VSIX. The versioned VSIX and SHA-256 checksum are produced only after those checks pass.

## Documents and privacy

Build caches in this extension's default VS Code storage are checked on activation and daily. Only caches unused for 30 days are removed; open sessions (including stopped previews), running engines, and recently changed output keep their caches. Older caches without usage records receive a full 30-day grace period first. Custom `realtimeTex.buildDir` locations are excluded. Reopening an expired cache triggers a fresh compile; source files and exported PDFs outside the cache are unaffected.

Your papers stay on your computer. The repository and VSIX exclude local paper builds, screenshots, previews, debug bundles, personal configuration and temporary files. Debugging is off by default; if enabled, bundles can contain document source and remain in local storage. Do not commit those bundles. Test fixtures in this repository are synthetic or public upstream fixtures.

## Attribution and license

MIT. Original VS Code extension copyright © 2026 Henry Yang. The engine is based on realtime-tex `v0.0.5`, commit `e0ad11765ec016846b6e07619081f0528621636b`, copyright © 2026 Henry Yang and the realtime-tex contributors. Original copyright and permission notices are preserved in the root and engine/resource licenses; notices of the bundled third-party libraries are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). This enhanced fork is maintained independently and does not imply upstream endorsement.
