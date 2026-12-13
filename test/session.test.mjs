import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const root = fileURLToPath(new URL('..', import.meta.url));
const { outputFiles } = await build({ absWorkingDir: root,
  stdin: { contents: "export { Session } from './src/session'; export * as vscode from './test/bench/vscodeShim';", resolveDir: root, loader: 'ts' },
  bundle: true, write: false, platform: 'node', format: 'cjs', target: 'node18', logLevel: 'silent',
  alias: { vscode: './test/bench/vscodeShim.ts' }, external: ['./config', './buildCache', './rtexProcess', 'fs', 'child_process'] });
const require = createRequire(import.meta.url);
const tick = () => new Promise(resolve => setImmediate(resolve));
function deferred() {
  let resolve;
  const promise = new Promise(yes => { resolve = yes; });
  return { promise, resolve };
}
async function until(check) {
  for (let i = 0; i < 40 && !check(); i++) await tick();
  assert.ok(check(), 'expected asynchronous work to begin');
}

function harness(t, project = '/synthetic', buildDir = path.join(project, 'build'), cacheRoot = undefined) {
  const processes = [], watchers = [], outputs = [], leases = [], preserved = [];
  const cache = { discoverBuildCacheRoots: async () => [],
    preserveCustomBuildCaches: async (_roots, directory) => { preserved.push(directory); },
    async holdBuildCache(root, directory) {
    const lease = { root, directory, released: false, async release() { this.released = true; } };
    leases.push(lease);
    return lease;
  } };
  const io = { ...fs.promises, readFileSync: fs.readFileSync, mkdir: async () => undefined,
    readdir: async () => [] };
  const config = { buildDirFor: () => buildDir, managedBuildRoot: () => cacheRoot, debugDir: () => undefined,
    engineArgs: () => [], processEnv: () => ({}), resolveServer: () => ({ path: '/fake/rtex', version: 'test' }),
    exportPathFor: () => path.join(project, 'export.pdf') };
  class RtexProcess extends EventEmitter {
    running = false;
    commands = [];
    stopGate = undefined;
    constructor() { super(); processes.push(this); }
    start() { this.running = true; }
    async stop() {
      await this.stopGate?.promise;
      this.running = false;
      this.emit('exit', { code: 0, signal: null, requested: true, stderrTail: [] });
    }
    send(command, reply) { this.commands.push({ command, reply }); }
    request(command) {
      return new Promise(resolve => this.commands.push({ command, reply: resolve }));
    }
  }
  const context = vm.createContext({ module: { exports: {} }, Buffer, process, console, setTimeout, clearTimeout, setInterval, clearInterval,
    require(id) {
      if (id === './config') return config;
      if (id === './buildCache') return cache;
      if (id === './rtexProcess') return { RtexProcess };
      if (id === 'fs') return { ...fs, readFileSync: (...args) => io.readFileSync(...args), promises: io };
      if (id === 'child_process') return { execFile: (_cmd, _args, _opts, cb) => cb(null, 'test') };
      return require(id);
    } });
  vm.runInContext(outputFiles[0].text, context);
  const { Session, vscode } = context.module.exports;
  vscode.workspace.createFileSystemWatcher = () => {
    const watcher = { disposed: false, dispose() { this.disposed = true; },
      onDidChange(fn) { this.change = fn; return { dispose() {} }; },
      onDidCreate(fn) { this.create = fn; return { dispose() {} }; },
      onDidDelete(fn) { this.delete = fn; return { dispose() {} }; } };
    watchers.push(watcher);
    return watcher;
  };
  const ctx = { extensionUri: vscode.Uri.file(root), globalStorageUri: vscode.Uri.file('/synthetic/storage') };
  const diagnostics = new vscode.DiagnosticCollection();
  const session = new Session(ctx, path.join(project, 'main.tex'), { appendLine() {} }, diagnostics);
  session.onOutput(output => outputs.push(output));
  t.after(() => { session.dispose(); for (const proc of processes) proc.stopGate?.resolve(); });
  return { session, processes, watchers, outputs, diagnostics, io, config, vscode, cache, leases, preserved };
}

test('cache protection spans restarts, stopped previews and unfinished engine shutdown', async t => {
  const h = harness(t, '/synthetic', '/managed/build/cache', '/managed/build');
  await h.session.start();
  assert.equal(h.leases.length, 1);
  const lease = h.leases[0];
  assert.equal(lease.directory, h.session.buildDir);
  await h.session.stop();
  assert.equal(lease.released, false, 'a stopped preview can still read its cached PDF');
  await h.session.start();
  assert.equal(h.leases.length, 1, 'restart retains the same protection');
  const proc = h.processes.at(-1);
  proc.stopGate = deferred();
  h.session.dispose();
  await tick();
  assert.equal(lease.released, false, 'shutdown must finish before the cache becomes unused');
  proc.stopGate.resolve();
  await h.session.stop();
  assert.equal(lease.released, true);
});

test('stop and dispose cancel startup while waiting for cache protection', async t => {
  for (const action of ['stop', 'dispose']) {
    const h = harness(t, '/synthetic', '/managed/build/cache', '/managed/build');
    const gate = deferred();
    let waiting = false, released = false;
    h.cache.holdBuildCache = async () => {
      waiting = true;
      await gate.promise;
      return { async release() { released = true; } };
    };
    const starting = h.session.start();
    await until(() => waiting);
    assert.equal(h.processes.length, 0);
    await h.session[action]();
    gate.resolve();
    await starting;
    assert.equal(released, true);
    assert.equal(h.processes.length, 0);
  }
});

test('custom build locations do not acquire managed-cache protection', async t => {
  const h = harness(t);
  await h.session.start();
  assert.equal(h.processes.length, 1);
  assert.equal(h.leases.length, 0);
  assert.deepEqual(h.preserved, [h.session.buildDir]);
});

const layout = { event: 'LayoutUpdate', versions: { layout_version: 1 }, pages_total: 1,
  pages_changed: [{ page: 1, dl: { fonts: {}, lines: [], other: [], flags: [] } }], placements: [],
  eligible_paragraphs: [], convergence: { state: 'Converged' }, compile: { state: 'Ok' }, source_revision: 1, wall_ms: 1 };

const standalone = '\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\nExample.\n\\end{document}\n';
function editor(h, rel, text, isDirty = false) {
  const fileName = path.join(h.session.projectRoot, rel);
  const doc = { fileName, uri: h.vscode.Uri.file(fileName), isDirty, isClosed: false, getText: () => text,
    get lineCount() { return text.split('\n').length; },
    lineAt: () => ({ range: { end: {} } }), offsetAt: () => text.length,
    insert(at, addition) {
      text = text.slice(0, at) + addition + text.slice(at);
      doc.isDirty = true;
      h.session.onDidChangeDocument({ document: doc, contentChanges: [{ rangeOffset: at, rangeLength: 0, text: addition }] });
    } };
  h.vscode.workspace.textDocuments.push(doc);
  h.session.onDidOpenDocument(doc);
  return doc;
}

test('a standalone main ignores unrelated TeX buffers and disk events throughout their lifecycle', async t => {
  const h = harness(t);
  const sibling = editor(h, 'other.tex', 'older draft', true);
  const disk = standalone.replace('{article}', '[11pt,reqno]{amsart}')
    .replace('{amsmath}', '{amsmath, amssymb, mathtools}\n\\usepackage[dvipsnames]{xcolor}');
  const main = editor(h, 'main.tex', disk);
  h.io.readFileSync = () => disk;
  const reads = [];
  h.io.readFile = async file => { reads.push(file); return 'latest disk text'; };
  h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
  await h.session.start();
  const proc = h.processes[0];
  proc.emit('event', layout);
  sibling.insert(0, 'unrelated ');
  sibling.isClosed = true;
  h.vscode.workspace.textDocuments.splice(0, 1);
  await h.session.onDidCloseDocument(sibling);
  for (const event of ['create', 'change', 'delete']) await h.watchers[0][event](sibling.uri);
  editor(h, 'other.tex', 'reopened document').insert(0, 'still unrelated ');
  assert.deepEqual(proc.commands.map(({ command }) => command.cmd), []);
  assert.deepEqual(reads, [], 'the watcher should skip unrelated source reads');
  main.insert(disk.indexOf('Example'), 'Edited ');
  assert.deepEqual(proc.commands.map(({ command }) => [command.cmd, command.path]), [['edit', 'main.tex']]);
});

test('bm and cleveref in standalone papers do not make neighbouring drafts trigger full layouts', async t => {
  for (const packages of ['amsmath,amsthm,bm', 'amsmath,amsthm,cleveref', 'bm, cleveref']) {
    const h = harness(t);
    const disk = standalone.replace('amsmath', packages);
    h.io.readFileSync = () => disk;
    const main = editor(h, 'main.tex', disk);
    await h.session.start();
    const draft = editor(h, 'draft.tex', 'Independent notes.');
    draft.insert(0, 'Latest ');
    assert.equal(h.processes[0].commands.length, 0, packages);
    main.insert(disk.indexOf('Example.'), '\\input{draft}');
    assert.deepEqual(await commandsBeforeExport(h), [
      ['set_document', 'draft.tex', 'Latest Independent notes.'], ['edit', 'main.tex', '\\input{draft}'],
    ]);
  }
});

const fileGet = '\\ExplSyntaxOn\\file_get:nnN{chapter}{}{\\l_tmpa_tl}\\tl_use:N\\l_tmpa_tl\\ExplSyntaxOff';

test('new indirect inputs restore dirty editors before the initiating main edit', async t => {
  for (const [at, addition] of [['\\usepackage', '\\usepackage{syntheticreader}\n'], ['Example.', fileGet]]) {
    const h = harness(t);
    h.io.readFileSync = () => standalone;
    const main = editor(h, 'main.tex', standalone);
    await h.session.start();
    const chapter = editor(h, 'chapter.tex', 'dirty', true);
    chapter.insert(0, 'latest ');
    const proc = h.processes[0];
    assert.equal(proc.commands.length, 0);
    main.insert(standalone.indexOf(at), addition);
    assert.deepEqual(proc.commands.map(({ command }) => [command.cmd, command.path, command.text]),
      [['set_document', 'chapter.tex', 'latest dirty'], ['edit', 'main.tex', addition]]);
  }
});

async function commandsBeforeExport(h) {
  const proc = h.processes[0];
  const exporting = h.session.exportPdf();
  await until(() => proc.commands.at(-1)?.command.cmd === 'export_pdf');
  const commands = proc.commands.slice(0, -1).map(({ command }) => [command.cmd, command.path, command.text]);
  proc.commands.at(-1).reply({ reply: 'export_pdf', job_id: 1 });
  proc.emit('event', { event: 'PdfExported', job_id: 1, path: '/synthetic/export.pdf', status: { state: 'Ok' }, converged: true });
  assert.equal(await exporting, '/synthetic/export.pdf');
  return commands;
}

test('a newly typed input activates the latest unsaved sibling and incremental edits before export', async t => {
  const h = harness(t);
  const disk = standalone.replace('Example.', '\\inpu{chapter}');
  h.io.readFileSync = () => disk;
  const main = editor(h, 'main.tex', disk);
  await h.session.start();
  const proc = h.processes[0];
  const chapter = editor(h, 'chapter.tex', 'unsaved draft', true);
  chapter.insert(0, 'Latest ');
  assert.equal(proc.commands.length, 0);
  main.insert(disk.indexOf('{chapter}'), 't');
  chapter.insert(0, 'New ');
  assert.deepEqual(await commandsBeforeExport(h), [
    ['set_document', 'chapter.tex', 'Latest unsaved draft'], ['edit', 'main.tex', 't'], ['edit', 'chapter.tex', 'New '],
  ]);
});

for (const [name, disk] of [
  ['doc', standalone.replace('amsmath', 'doc').replace('Example.', '\\DocInput{chapter}')],
  ['expl3', standalone.replace('Example.', fileGet)],
  ['external package', standalone.replace('{amsmath}', '[demo]{amsmath, syntheticreader}').replace('Example.', '\\readchapter{chapter}')],
  ['external class', standalone.replace('article', 'syntheticbook').replace('Example.', '\\readchapter{chapter}')],
]) {
  test(name + ' keeps extensionless inputs synchronized on disk and before immediate export', async t => {
    const h = harness(t);
    h.io.readFileSync = () => disk;
    editor(h, 'main.tex', disk);
    await h.session.start();
    h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
    h.io.readFile = async () => 'saved';
    await h.watchers[0].change(h.vscode.Uri.file('/synthetic/chapter.tex'));
    const chapter = editor(h, 'chapter.tex', 'dirty', true);
    chapter.insert(0, 'latest ');
    assert.deepEqual(await commandsBeforeExport(h), [
      ['set_document', 'chapter.tex', 'saved'], ['set_document', 'chapter.tex', 'dirty'], ['edit', 'chapter.tex', 'latest '],
    ]);
  });
}

test('literal, nested and computed inputs keep editor and watcher synchronization', async t => {
  for (const directive of ['\\input{chapter}', '\\input chapter', '\\include*{chapter}', '\\subfile{chapter}',
    '\\input{\\jobname-part}', '\\import{dir/}{chapter}', '\\InputIfFileExists{chapter.tex}{}{}',
    '\\@input{chapter}', '\\csname input\\endcsname{chapter}', '\\includestandalone{chapter}', '\\inputminted{tex}{chapter}',
    '\\usetikzlibrary{chapter}', '\\usepgflibrary{chapter}', '\\usepgfplotslibrary{chapter}',
    '\\CatchFileDef{\\text}{chapter}{}', '\\CatchFileEdef{\\text}{chapter}{}']) {
    const h = harness(t);
    const disk = standalone.replace('Example.', directive);
    h.io.readFileSync = () => disk;
    const chapter = editor(h, 'chapter.tex', '\\input{nested}', true);
    editor(h, 'main.tex', disk);
    await h.session.start();
    chapter.insert(0, 'New ');
    h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
    h.io.readFile = async () => 'changed nested source';
    await h.watchers[0].change(h.vscode.Uri.file('/synthetic/nested.tex'));
    assert.deepEqual(h.processes[0].commands.map(({ command }) => [command.cmd, command.path]),
      [['set_document', 'chapter.tex'], ['edit', 'chapter.tex'], ['set_document', 'nested.tex']], directive);
  }
});

test('local .code.tex libraries restore open editor buffers on startup, creation and deletion', async t => {
  const name = 'tikzlibrarylocal.code.tex';
  for (const event of ['startup', 'create', 'delete']) {
    const h = harness(t);
    h.io.readFileSync = () => standalone;
    if (event === 'startup') h.io.readdir = async () => [name];
    const chapter = editor(h, 'chapter.tex', 'Unsaved chapter', true);
    await h.session.start();
    const proc = h.processes[0];
    if (event !== 'startup') {
      assert.equal(proc.commands.length, 0);
      const missing = async () => { throw Object.assign(new Error('deleted library'), { code: 'ENOENT' }); };
      h.io.stat = event === 'delete' ? missing : async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
      h.io.readFile = event === 'delete' ? missing : async () => '\\input{chapter}';
      await h.watchers[0][event](h.vscode.Uri.file('/synthetic/' + name));
    }
    assert.equal(proc.commands[0]?.command.text, chapter.getText(), event);
    if (event !== 'startup') {
      assert.equal(proc.commands[1].command.path, name);
      assert.equal(proc.commands[1].command.cmd, event === 'delete' ? 'remove_document' : 'set_document');
    }
  }
});

test('both the startup disk main and a dirty main can require other sources', async t => {
  const withInput = standalone.replace('Example.', '\\input{chapter}');
  for (const [disk, unsaved] of [[standalone, withInput], [withInput, standalone]]) {
    const h = harness(t);
    h.io.readFileSync = () => disk;
    editor(h, 'chapter.tex', 'Latest chapter', true);
    editor(h, 'main.tex', unsaved, true);
    await h.session.start();
    assert.deepEqual(h.processes[0].commands.map(({ command }) => [command.path, command.text]),
      [['chapter.tex', 'Latest chapter'], ['main.tex', unsaved]]);
  }
});

test('a local package or a closed main gaining an input restores open buffers until restart', async t => {
  for (const file of ['main.tex', 'amsmath.sty']) {
    const h = harness(t);
    h.io.readFileSync = () => standalone;
    const chapter = editor(h, 'chapter.tex', 'Unsaved', true);
    await h.session.start();
    const proc = h.processes[0];
    assert.equal(proc.commands.length, 0);
    h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
    h.io.readFile = async () => standalone.replace('Example.', '\\input{chapter}');
    await h.watchers[0].change(h.vscode.Uri.file('/synthetic/' + file));
    assert.equal(proc.commands[0].command.path, 'chapter.tex');
    assert.equal(proc.commands[0].command.text, chapter.getText());
    chapter.insert(0, 'Latest ');
    assert.equal(proc.commands.at(-1).command.cmd, 'edit');
    await h.session.restart();
    assert.equal(h.processes[1].commands.length, 0);
    h.io.readdir = async () => ['article.cls'];
    await h.session.restart();
    assert.equal(h.processes[2].commands[0].command.text, chapter.getText());
  }
});

test('a failed disk pass cannot replace startup while a newer editor snapshot compiles', async t => {
  const h = harness(t);
  editor(h, 'main.tex', standalone, true);
  const screens = [];
  h.session.onScreen(screen => screens.push(screen.screen));
  await h.session.start();
  const proc = h.processes[0];
  proc.commands.find(c => c.command.cmd === 'set_document').reply({
    reply: 'set_document', result: { routed: 'preamble', reasons: [], source_revision: 2 },
  });
  const failed = { ...layout, compile: { state: 'Failed' }, pages_total: 0, pages_changed: [] };
  proc.emit('event', { ...failed, source_revision: 1 });
  assert.equal(screens.includes('error'), false);
  assert.equal(h.session.status.pending, true);
  proc.emit('event', { ...failed, source_revision: 2 });
  assert.equal(screens.at(-1), 'error');
  assert.equal(h.session.status.pending, false);
});

test('accepted layouts bind their own PDF snapshot through pending and failed passes', async t => {
  const h = harness(t);
  await h.session.start();
  const proc = h.processes[0];
  proc.emit('event', { ...layout, versions: { layout_version: 7 }, pdf_fallback: null });
  const accepted = h.outputs.findLast(output => output.kind === 'layout');
  assert.equal(accepted.pdfPath, '/synthetic/build/bg/layout-7.pdf',
    'host-detected missing glyphs must not read the moving main.pdf alias');
  assert.equal(h.session.layoutVersion, 7);
  assert.equal(h.session.layoutPdfPath, accepted.pdfPath);
  assert.equal(h.session.pdfPath, '/synthetic/build/bg/main.pdf', 'outline sidecars retain the main document basename');

  h.session.recompile();
  assert.equal(h.session.layoutVersion, 7, 'a pending pass cannot change the accepted PDF');
  assert.equal(h.session.layoutPdfPath, accepted.pdfPath);
  proc.emit('event', { ...layout, versions: { layout_version: 8 }, compile: { state: 'Failed' },
    pages_total: 0, pages_changed: [], pdf_fallback: '/synthetic/build/bg/layout-8.pdf' });
  assert.equal(h.outputs.filter(output => output.kind === 'layout').length, 1);
  assert.equal(h.session.layoutVersion, 7, 'a failed pass leaves the accepted preview current');
  assert.equal(h.session.layoutPdfPath, accepted.pdfPath);
  assert.equal(h.session.model.hasLayout, true);

  proc.emit('event', { ...layout, versions: { layout_version: 9 },
    convergence: { state: 'Stale', pending_since: 2 }, pdf_fallback: '/synthetic/build/bg/layout-9.pdf' });
  assert.equal(h.session.layoutVersion, 9, 'a stale but accepted layout still owns its PDF');
  assert.equal(h.session.layoutPdfPath, '/synthetic/build/bg/layout-9.pdf');
  assert.equal(h.outputs.findLast(output => output.kind === 'layout').pdfPath, h.session.layoutPdfPath);
});

test('a new engine session clears the accepted PDF binding with its preview model', async t => {
  const h = harness(t);
  await h.session.start();
  const old = h.processes[0];
  old.emit('event', { ...layout, versions: { layout_version: 7 } });
  await h.session.stop();
  assert.equal(h.session.layoutVersion, 7, 'a stopped preview can still replay its accepted layout');
  assert.equal(h.session.layoutPdfPath, '/synthetic/build/bg/layout-7.pdf');
  await h.session.start();
  assert.equal(h.session.model.hasLayout, false);
  assert.equal(h.session.layoutVersion, 0);
  assert.equal(h.session.layoutPdfPath, '');
  old.emit('event', { ...layout, versions: { layout_version: 8 } });
  assert.equal(h.session.layoutVersion, 0, 'late events from the stopped process cannot restore an old binding');
  h.processes[1].emit('event', layout);
  assert.equal(h.session.layoutVersion, 1);
  assert.equal(h.session.layoutPdfPath, '/synthetic/build/bg/layout-1.pdf');
});

test('clean editor buffers normalize mixed line endings and BOM before incremental edits', async t => {
  for (const opening of ['startup', 'main', 'source-jump']) {
    for (const disk of ['First\r\nSecond\nTarget.', '\uFEFFFirst\nSecond\nTarget.', 'First\nSecond\nTarget.']) {
      const h = harness(t), rel = opening === 'source-jump' ? 'chapter.tex' : 'main.tex';
      let text = disk.replace(/^\uFEFF/, '').replaceAll('\r\n', '\n');
      h.io.readFileSync = () => disk;
      const doc = { fileName: `/synthetic/${rel}`, uri: h.vscode.Uri.file(`/synthetic/${rel}`),
        isDirty: false, isClosed: false, getText: () => text, lineCount: 3,
        lineAt: () => ({ range: { end: { character: 'Target.'.length } } }),
        offsetAt: pos => text.length - 'Target.'.length + pos.character };
      if (opening === 'startup') h.vscode.workspace.textDocuments.push(doc);
      await h.session.start();
      if (opening !== 'startup') {
        h.vscode.workspace.textDocuments.push(doc);
        if (opening === 'source-jump') h.session.openingSourceFiles.add(rel);
        h.session.onDidOpenDocument(doc);
        h.session.openingSourceFiles.clear();
      }
      const proc = h.processes[0];
      assert.equal(proc.commands.length, disk === text ? 0 : 1, `${opening}: synchronize only changed disk/editor representations`);
      let engineText = disk;
      for (const { command } of proc.commands) {
        assert.equal(command.cmd, 'set_document');
        engineText = command.text;
      }
      const at = text.indexOf('Target');
      text = text.slice(0, at) + 'Latest' + text.slice(at + 'Target'.length);
      h.session.onDidChangeDocument({ document: doc,
        contentChanges: [{ rangeOffset: at, rangeLength: 'Target'.length, text: 'Latest' }] });
      const edit = proc.commands.at(-1).command;
      assert.equal(edit.cmd, 'edit');
      const bytes = Buffer.from(engineText);
      engineText = Buffer.concat([bytes.subarray(0, edit.start), Buffer.from(edit.text), bytes.subarray(edit.end)]).toString();
      assert.equal(engineText, text, `${opening}: editor and engine must apply the edit at the same byte`);
    }
  }
});

test('first source jumps survive representation normalization but reject concurrent source edits', async t => {
  for (const disk of ['First\nSecond\nTarget.', '\uFEFFFirst\nSecond\nTarget.', 'First\r\nSecond\nTarget.\r\nLast.']) {
    for (const concurrentEdit of [false, true]) {
      const h = harness(t), PT = 65536;
      await h.session.start();
      let text = disk.replace(/^\uFEFF/, '').replaceAll('\r\n', '\n');
      const doc = { fileName: '/synthetic/chapter.tex', uri: h.vscode.Uri.file('/synthetic/chapter.tex'),
        isDirty: false, isClosed: false, version: 1, getText: () => text,
        get lineCount() { return text.split('\n').length; },
        offsetAt: pos => text.split('\n').slice(0, pos.line).reduce((n, line) => n + line.length + 1, 0) + pos.character,
        lineAt: i => ({ text: text.split('\n')[i], firstNonWhitespaceCharacterIndex: 0,
          range: new h.vscode.Range(i, 0, i, text.split('\n')[i].length) }) };
      h.io.readFileSync = () => disk;
      h.vscode.workspace.openTextDocument = async () => {
        h.vscode.workspace.textDocuments.push(doc);
        h.session.onDidOpenDocument(doc);
        if (concurrentEdit) {
          text = 'Inserted\n' + text;
          doc.version++;
          h.session.onDidChangeDocument({ document: doc, contentChanges: [{ rangeOffset: 0, rangeLength: 0, text: 'Inserted\n' }] });
        }
        return doc;
      };
      let shown = 0;
      h.vscode.window.showTextDocument = async () => {
        shown++;
        return { document: doc, revealRange() {}, setDecorations() {} };
      };
      h.session.model.applyLayout({ pages: [{ page: 1, exact: true, hash: 1, dl: {
        kind: 'page', width: 600 * PT, height: 800 * PT, depth: 0, other: [], flags: [], source_revision: 1, fonts: {},
        lines: [{ x: 10 * PT, y: 100 * PT, w: 30 * PT, h: 8 * PT, d: 2 * PT, items: [],
          source_anchors: [{ x: 10 * PT, w: 5 * PT, file: 'chapter.tex', line: 2, kind: 'g' }] }],
      } }], pagesTotal: 1, placements: [], keepFromRevision: null });
      assert.equal(await h.session.jumpToSource(1, 10 * PT, 100 * PT), !concurrentEdit);
      assert.equal(shown, concurrentEdit ? 0 : 1);
      assert.equal(h.processes[0].commands.filter(c => c.command.cmd === 'set_document').length,
        disk === text.replace(/^Inserted\n/, '') ? 0 : 1);
    }
  }
});

test('deleted closed sources are removed from the engine while open buffers remain authoritative', async t => {
  const h = harness(t);
  await h.session.start();
  const uri = h.vscode.Uri.file('/synthetic/chapter.tex');
  const missing = () => Promise.reject(Object.assign(new Error('missing'), { code: 'ENOENT' }));
  h.io.stat = missing;
  h.io.readFile = missing;
  const doc = { uri, fileName: uri.fsPath, isClosed: false, isDirty: true, getText: () => 'unsaved chapter' };
  h.vscode.workspace.textDocuments.push(doc);
  h.session.onDidOpenDocument(doc);
  const proc = h.processes[0];
  proc.commands.length = 0;
  await h.watchers[0].change(uri);
  assert.equal(proc.commands.length, 0, 'deletion cannot erase an open unsaved buffer');
  h.vscode.workspace.textDocuments.length = 0;
  doc.isClosed = true;
  await h.session.onDidCloseDocument(doc);
  assert.equal(proc.commands.at(-1)?.command.cmd, 'remove_document');
  assert.equal(proc.commands.at(-1)?.command.path, 'chapter.tex');
  proc.commands.length = 0;
  await h.watchers[0].change(uri);
  assert.equal(proc.commands.at(-1)?.command.cmd, 'remove_document');
});

test('a source read permission error cannot erase the engine buffer', async t => {
  const h = harness(t);
  await h.session.start();
  h.io.readFile = async () => { throw Object.assign(new Error('denied'), { code: 'EACCES' }); };
  h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
  await h.watchers[0].change(h.vscode.Uri.file('/synthetic/chapter.tex'));
  assert.equal(h.processes[0].commands.length, 0);
});

test('live server startup leaves background pending state to layout delivery in either event order', async t => {
  for (const startsBeforeLayout of [false, true]) {
    const h = harness(t);
    await h.session.start();
    const proc = h.processes[0];
    proc.emit('event', layout);
    h.session.sendDocument(proc, 'main.tex', 'changed preamble');
    proc.commands.at(-1).reply({ reply: 'set_document', result: { source_revision: 2, routed: 'preamble', reasons: [] } });
    assert.equal(h.session.status.pending, true, 'the preamble edit schedules a full compile');
    const delivered = { ...layout, source_revision: 2, versions: { layout_version: 2 } };
    if (!startsBeforeLayout) proc.emit('event', delivered);
    for (const state of ['Starting', 'Ready']) {
      proc.emit('event', { event: 'EngineState', state, engine_generation: 1 });
      assert.equal(h.session.status.pending, startsBeforeLayout, `${state} does not schedule or finish a layout`);
    }
    if (startsBeforeLayout) proc.emit('event', delivered);
    assert.equal(h.session.status.pending, false, 'the successful layout finishes the pass');

    h.session.recompile();
    proc.emit('event', { event: 'EngineState', state: 'Ready', engine_generation: 1 });
    assert.equal(h.session.status.pending, true, 'server readiness cannot finish a newer requested pass');
    proc.emit('event', delivered);
    assert.equal(h.session.status.pending, false);
  }
});

test('formula closing delimiters beat trailing prose while direct body rows remain precise', async t => {
  const h = harness(t), PT = 65536;
  const lines = ['\\begin{proof}', '\\begin{align}', 'a&=b', 'c&=d', '\\end{align}\\end{proof} where constants are positive.'];
  const doc = { fileName: '/synthetic/main.tex', uri: h.vscode.Uri.file('/synthetic/main.tex'),
    lineCount: lines.length, lineAt: line => ({ text: lines[line] }) };
  const glyphs = (text, font, y) => [...text].map((char, i) => ['g', font, char.charCodeAt(0), null, (10 + 5 * i) * PT, y * PT, 5 * PT, 0]);
  const row = (text, font, y, line, kind) => ({ x: 10 * PT, y: y * PT, w: text.length * 5 * PT, h: 8 * PT, d: 2 * PT,
    items: glyphs(text, font, y), source_anchors: [{ x: 10 * PT, w: 5 * PT, file: 'main.tex', line, kind }] });
  h.session.model.applyLayout({ pages: [{ page: 1, exact: true, hash: 1, dl: {
    kind: 'page', width: 600 * PT, height: 800 * PT, depth: 0, other: [], flags: [], source_revision: 1,
    fonts: { 1: { id: 1, name: 'cmmi10', size: 10 * PT }, 2: { id: 2, name: 'cmr10', size: 10 * PT } },
    lines: [row('a', 1, 100, 5, 'mg'), row('c', 1, 120, 4, 'mg'), row('where', 2, 150, 5, 'g')],
  } }], pagesTotal: 1, placements: [], keepFromRevision: null });
  for (const [line, character, baseline] of [[4, 0, 100], [4, 5, 100], [3, 0, 120], [4, lines[4].indexOf('where') + 1, 150]]) {
    assert.equal(await h.session.revealInPreview(doc, new h.vscode.Position(line, character), true), true);
    assert.equal(h.outputs.at(-1).target.y, baseline * PT, `${line}:${character}`);
  }
});

test('exact math-row ranges take precedence when the same source line also closes the display', async t => {
  const h = harness(t), PT = 65536;
  const text = '\\begin{align} a&=b \\\\ c&=d\\end{align}';
  const start = text.indexOf('c&=d');
  const doc = { fileName: '/synthetic/main.tex', uri: h.vscode.Uri.file('/synthetic/main.tex'), lineCount: 1,
    lineAt: () => ({ text }) };
  h.session.model.applyLayout({ pages: [{ page: 1, exact: true, hash: 1, dl: {
    kind: 'page', width: 600 * PT, height: 800 * PT, depth: 0, other: [], flags: [], source_revision: 1, fonts: {},
    lines: [{ x: 10 * PT, y: 100 * PT, w: 5 * PT, h: 8 * PT, d: 2 * PT,
      items: [['g', 1, 97, null, 10 * PT, 100 * PT, 5 * PT, 0]],
      source_anchors: [{ x: 10 * PT, w: 5 * PT, file: 'main.tex', line: 1, kind: 'mg' },
        { x: 10 * PT, w: 5 * PT, y: 120 * PT, file: 'main.tex', line: 1, end_line: 1,
          start_column: start, end_column: start + 4, kind: 'mr' }] }],
  } }], pagesTotal: 1, placements: [], keepFromRevision: null });
  assert.equal(await h.session.revealInPreview(doc, new h.vscode.Position(0, start), true), true);
  assert.equal(h.outputs.at(-1).target.y, 120 * PT);
});

test('custom build directories preserve sibling source startup, close, watcher and incremental edits', async t => {
  for (const [project, buildDir] of [
    ['/synthetic', '/synthetic/build'], ['/synthetic', '/synthetic/build/'],
    ['/synthetic', '/synthetic/staging/../build'], ['/synthetic-other', '/synthetic'],
  ]) {
    const h = harness(t, project, buildDir), reads = [];
    let text = 'unsaved source';
    const doc = { fileName: path.join(project, 'building.tex'), uri: h.vscode.Uri.file(path.join(project, 'building.tex')),
      isDirty: true, isClosed: false, getText: () => text, lineCount: 1,
      lineAt: () => ({ range: { end: { character: text.length } } }), offsetAt: pos => pos.character };
    h.vscode.workspace.textDocuments.push(doc);
    await h.session.start();
    const commands = h.processes[0].commands;
    assert.deepEqual(commands.map(({ command }) => [command.cmd, command.path, command.text]),
      [['set_document', 'building.tex', text]], buildDir);
    h.io.readFile = async file => { reads.push(file); return 'saved source'; };
    doc.isClosed = true;
    h.vscode.workspace.textDocuments.length = 0;
    await h.session.onDidCloseDocument(doc);
    assert.equal(commands.at(-1).command.text, 'saved source');
    assert.deepEqual(reads, [doc.fileName]);
    h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
    h.io.readFile = async file => { reads.push(file); return 'external source'; };
    await h.watchers[0].change(doc.uri);
    assert.equal(commands.at(-1).command.text, 'external source');
    assert.equal(h.session.diskTexts.get('building.tex'), 'external source');
    assert.deepEqual(reads, [doc.fileName, doc.fileName]);
    text = 'reopened source';
    doc.isClosed = false;
    h.vscode.workspace.textDocuments.push(doc);
    h.session.onDidOpenDocument(doc);
    assert.equal(commands.at(-1).command.text, text);
    const end = text.length;
    text += '!';
    h.session.onDidChangeDocument({ document: doc, contentChanges: [{ rangeOffset: end, rangeLength: 0, text: '!' }] });
    assert.equal(commands.at(-1).command.cmd, 'edit');
    assert.equal(commands.at(-1).command.path, 'building.tex');
    assert.equal(commands.at(-1).command.text, '!');
    assert.equal(h.session.shadows.get('building.tex').text, text);
  }
});

test('custom build directories preserve referenced PDF figures in a same-prefix sibling directory', async t => {
  const project = await fs.promises.mkdtemp(path.join(os.tmpdir(), 'rtex-session-build-'));
  t.after(() => fs.promises.rm(project, { recursive: true, force: true }));
  const figures = path.join(project, 'build-figures'), figure = path.join(figures, 'figure.pdf');
  await fs.promises.mkdir(figures);
  await fs.promises.writeFile(path.join(figures, 'figure.tex'), 'synthetic standalone figure');
  for (const suffix of ['/build', '/build/', '/staging/../build']) {
    const h = harness(t, project, project + suffix);
    await h.session.start();
    h.session.model.pages.set(1, { page: 1, dl: { fonts: {}, lines: [], other: [['i', 1, 0, 0, 10, 10]],
      images_info: { '1': { file: 'build-figures/figure.pdf' } } } });
    await fs.promises.writeFile(figure, '%PDF-1.4\nsynthetic updated figure\n%%EOF\n');
    await h.watchers[0].change(h.vscode.Uri.file(figure));
    await new Promise(resolve => setTimeout(resolve, 450));
    const updates = h.outputs.filter(item => item.kind === 'inputsChanged');
    assert.equal(updates.length, 1, suffix);
    assert.deepEqual([...updates[0].files], [figure]);
    assert.equal(h.processes[0].commands.filter(item => item.command.cmd === 'request_layout').length, 1);
  }
});

test('build directory descendants and the filesystem root are excluded before source or watcher I/O', async t => {
  const sessions = [];
  for (const [buildDir, directory] of [
    ['/synthetic/build', '/synthetic/build'], ['/synthetic/build/', '/synthetic/build'],
    ['/synthetic/staging/../build', '/synthetic/build'], ['/synthetic/cache/', '/synthetic/cache'],
    ['/synthetic/staging/../cache', '/synthetic/cache'], ['/', '/synthetic'],
  ]) {
    const h = harness(t, '/synthetic', buildDir), io = [];
    h.io.stat = async file => { io.push(file); return { isDirectory: () => false }; };
    h.io.readFile = async file => { io.push(file); return 'generated source'; };
    const doc = { fileName: path.join(directory, 'generated.tex'), uri: h.vscode.Uri.file(path.join(directory, 'generated.tex')),
      isDirty: true, getText: () => 'unsaved generated source' };
    h.vscode.workspace.textDocuments.push(doc);
    await h.session.start();
    assert.equal(h.processes[0].commands.length, 0, buildDir);
    h.session.onDidOpenDocument(doc);
    h.session.onDidChangeDocument({ document: doc, contentChanges: [{ rangeOffset: 0, rangeLength: 0, text: '!' }] });
    await h.session.onDidCloseDocument(doc);
    await h.watchers[0].change(doc.uri);
    await h.watchers[0].change(h.vscode.Uri.file(path.join(directory, 'figure.pdf')));
    await h.watchers[0].change(h.vscode.Uri.file(path.resolve(buildDir)));
    await h.watchers[0].change(h.vscode.Uri.file(path.join(directory, 'nested', 'generated.tex')));
    await h.watchers[0].change(h.vscode.Uri.file(path.join(directory, 'nested', 'figure.pdf')));
    assert.deepEqual(io, [], buildDir);
    sessions.push(h);
  }
  await new Promise(resolve => setTimeout(resolve, 450));
  for (const h of sessions) {
    assert.equal(h.processes[0].commands.length, 0, h.session.buildDir);
    assert.equal(h.outputs.filter(item => item.kind === 'inputsChanged').length, 0);
  }
});

test('concurrent starts share one engine and one stop reaches it', async t => {
  const h = harness(t), gate = deferred();
  let reads = 0;
  h.io.mkdir = () => { reads++; return gate.promise; };
  const first = h.session.start(), second = h.session.start();
  assert.equal(first, second);
  await until(() => reads > 0);
  gate.resolve();
  await Promise.all([first, second]);
  assert.equal(reads, 1);
  assert.equal(h.processes.length, 1);
  await h.session.stop();
  assert.equal(h.processes[0].running, false);
});

test('stop and dispose cancel pending startup, including debug-directory preparation', async t => {
  for (const action of ['stop', 'dispose']) for (const debug of [false, true]) {
    const h = harness(t), gate = deferred();
    let reads = 0;
    if (debug) h.config.debugDir = () => '/debug';
    h.io.mkdir = () => { reads++; return reads === (debug ? 2 : 1) ? gate.promise : Promise.resolve(); };
    const starting = h.session.start();
    await until(() => reads === (debug ? 2 : 1));
    await h.session[action]();
    gate.resolve();
    await starting;
    assert.equal(h.processes.length, 0, `${action}, debug=${debug}`);
  }
});

test('overlapping restarts wait for exit and a later stop cancels a restart', async t => {
  const h = harness(t);
  await h.session.start();
  const old = h.processes[0];
  old.stopGate = deferred();
  const first = h.session.restart(), second = h.session.restart();
  await tick();
  assert.equal(h.processes.length, 1);
  old.stopGate.resolve();
  await Promise.all([first, second]);
  assert.equal(h.processes.length, 2);
  assert.equal(old.running, false);
  const current = h.processes[1];
  current.stopGate = deferred();
  const restarting = h.session.restart(), stopping = h.session.stop();
  current.stopGate.resolve();
  await Promise.all([restarting, stopping]);
  assert.equal(h.processes.length, 2);
  assert.equal(h.session.status.phase, 'stopped');
});

test('a start requested while stopping waits and survives the older stop', async t => {
  const h = harness(t);
  await h.session.start();
  const old = h.processes[0];
  old.stopGate = deferred();
  const stopping = h.session.stop(), starting = h.session.start();
  await tick();
  assert.equal(h.processes.length, 1);
  old.stopGate.resolve();
  await Promise.all([stopping, starting]);
  assert.equal(h.processes.length, 2);
  assert.equal(h.session.running, true);
  assert.equal(h.session.status.phase, 'starting');
});

test('late events, edit acknowledgements and spans from a stopped engine cannot change its replacement', async t => {
  const h = harness(t);
  await h.session.start();
  const old = h.processes[0];
  h.session.sendDocument(old, 'main.tex', 'old');
  const spans = h.session.spans('main.tex');
  const callbacks = old.commands.map(item => item.reply);
  await h.session.restart();
  old.emit('event', layout);
  callbacks[0]({ reply: 'set_document', result: { source_revision: 2, routed: 'preamble', reasons: [] } });
  callbacks[1]({ reply: 'spans', spans: [{ par_id: 99 }] });
  assert.equal((await spans).length, 0);
  assert.equal(h.session.model.hasLayout, false);
  assert.equal(h.session.status.phase, 'starting');
  assert.equal(h.session.status.pending, false);
  assert.equal(h.session.editsInFlight.size, 0);
  assert.equal(h.session.spansKnown.size, 0);
  h.processes[1].emit('event', layout);
  assert.equal(h.session.status.phase, 'live');
});

test('PDF figures refresh but document PDFs, configured exports and build files do not', async t => {
  const project = await fs.promises.mkdtemp(path.join(os.tmpdir(), 'rtex-session-'));
  t.after(() => fs.promises.rm(project, { recursive: true, force: true }));
  await fs.promises.writeFile(path.join(project, 'main.tex'), 'synthetic');
  await fs.promises.writeFile(path.join(project, 'figure.tex'), 'synthetic standalone figure');
  const h = harness(t, project);
  await h.session.start();
  const change = file => h.watchers[0].change(h.vscode.Uri.file(path.join(project, file)));
  for (const file of ['main.pdf', 'export.pdf', 'build/figure.pdf', 'main.aux', 'figure.pdf']) await change(file);
  await new Promise(resolve => setTimeout(resolve, 450));
  assert.equal(h.outputs.filter(item => item.kind === 'inputsChanged').length, 0);
  h.session.model.pages.set(1, { page: 1, dl: { fonts: {}, lines: [], other: [['i', 1, 0, 0, 10, 10]],
    images_info: { '1': { file: 'figure.pdf' } } } });
  await change('figure.pdf');
  await new Promise(resolve => setTimeout(resolve, 450));
  const updates = h.outputs.filter(item => item.kind === 'inputsChanged');
  assert.equal(updates.length, 1);
  assert.equal(updates[0].files[0], path.join(project, 'figure.pdf'));
  assert.equal(h.processes[0].commands.filter(item => item.command.cmd === 'request_layout').length, 1);
  const page = h.session.model.pages.get(1);
  h.session.model.pages.clear();
  h.session.model.overlays.set(1, { dl: page.dl });
  await change('figure.pdf');
  await new Promise(resolve => setTimeout(resolve, 450));
  assert.equal(h.outputs.filter(item => item.kind === 'inputsChanged').length, 2);
});

test('stopping clears debounced input refresh and ignores an already pending watcher read', async t => {
  const h = harness(t);
  h.io.stat = async () => ({ isDirectory: () => false });
  await h.session.start();
  const watcher = h.watchers[0];
  await watcher.change(h.vscode.Uri.file('/synthetic/figure.pdf'));
  const gate = deferred();
  h.io.stat = () => gate.promise;
  const reading = watcher.change(h.vscode.Uri.file('/synthetic/second.pdf'));
  await h.session.restart();
  gate.resolve({ isDirectory: () => false });
  await reading;
  await new Promise(resolve => setTimeout(resolve, 450));
  assert.equal(watcher.disposed, true);
  assert.equal(h.outputs.filter(item => item.kind === 'inputsChanged').length, 0);
  assert.equal(h.processes[1].commands.length, 0);
});

test('failed startup can be retried and restart does not flash the stopped screen', async t => {
  const h = harness(t);
  h.io.mkdir = async () => { throw new Error('synthetic mkdir failure'); };
  await assert.rejects(h.session.start(), /synthetic mkdir failure/);
  h.io.mkdir = async () => undefined;
  await h.session.start();
  const screens = [];
  h.session.onScreen(screen => screens.push(screen.screen));
  await h.session.restart();
  assert.equal(h.processes.length, 2);
  assert.equal(screens.includes('stopped'), false);
  assert.equal(h.session.running, true);
});

test('a late document-close read cannot replace buffers in the new engine', async t => {
  const h = harness(t), gate = deferred();
  let text = 'unsaved';
  const doc = { fileName: '/synthetic/main.tex', uri: h.vscode.Uri.file('/synthetic/main.tex'),
    isDirty: true, getText: () => text };
  h.vscode.workspace.textDocuments.push(doc);
  await h.session.start();
  h.io.readFile = () => gate.promise;
  const closing = h.session.onDidCloseDocument(doc);
  text = 'new unsaved text';
  await h.session.restart();
  gate.resolve('old disk text');
  await closing;
  assert.equal(h.session.shadows.get('main.tex').text, text);
  assert.equal(h.processes[1].commands.length, 1);
  assert.equal(h.processes[1].commands[0].command.text, text);
});

test('exports observe completion before or in the same turn as acknowledgements and keep jobs separate', async t => {
  const h = harness(t);
  await h.session.start();
  const proc = h.processes[0], listeners = proc.listenerCount('event');
  const first = h.session.exportPdf(), second = h.session.exportPdf();
  await until(() => proc.commands.filter(item => item.command.cmd === 'export_pdf').length === 2);
  const requests = proc.commands.filter(item => item.command.cmd === 'export_pdf');
  const complete = (job_id, path) => proc.emit('event', { event: 'PdfExported', job_id, path,
    status: { state: 'Ok' }, converged: true, passes: 1 });
  complete(2, '/synthetic/second.pdf');
  requests[0].reply({ reply: 'export_pdf', job_id: 1 });
  complete(1, '/synthetic/first.pdf');
  requests[1].reply({ reply: 'export_pdf', job_id: 2 });
  let result;
  void Promise.all([first, second]).then(value => { result = value; });
  await until(() => result !== undefined);
  assert.deepEqual(result, ['/synthetic/first.pdf', '/synthetic/second.pdf']);
  assert.equal(proc.listenerCount('event'), listeners, 'all temporary listeners must be released');
});

test('export is submitted before later edits and reports a protected previous PDF', async t => {
  const h = harness(t);
  await h.session.start();
  let error;
  h.vscode.window.showErrorMessage = async message => { error = message; };
  h.vscode.window.withProgress = async (_, task) => { await tick(); return task(); };
  const proc = h.processes[0];
  const pending = h.session.exportPdf();
  const request = proc.commands.at(-1);
  assert.equal(request?.command.cmd, 'export_pdf');
  request.reply({ reply: 'export_pdf', job_id: 1 });
  proc.emit('event', { event: 'PdfExported', job_id: 1, path: null,
    status: { state: 'CompiledWithErrors', count: 2 }, converged: false, passes: 1 });
  assert.equal(await pending, undefined);
  assert.match(error, /not replaced.*2 error/);
});

test('export failure and engine exit before acknowledgement release their listeners', async t => {
  const h = harness(t);
  await h.session.start();
  const proc = h.processes[0], listeners = proc.listenerCount('event');
  const failing = h.session.exportPdf();
  await until(() => proc.commands.some(item => item.command.cmd === 'export_pdf'));
  proc.commands.find(item => item.command.cmd === 'export_pdf').reply({ reply: 'error', message: 'export refused' });
  await assert.rejects(failing, /export refused/);
  assert.equal(proc.listenerCount('event'), listeners);
  proc.commands.length = 0;
  const pending = h.session.exportPdf();
  await until(() => proc.commands.some(item => item.command.cmd === 'export_pdf'));
  let settled = false;
  void pending.then(value => { assert.equal(value, undefined); settled = true; });
  await h.session.stop();
  await until(() => settled);
  assert.equal(proc.listenerCount('event'), listeners);
});

test('a late export acknowledgement cannot register a job against the replacement engine', async t => {
  const h = harness(t);
  await h.session.start();
  const old = h.processes[0];
  const exporting = h.session.exportPdf();
  await until(() => old.commands.some(item => item.command.cmd === 'export_pdf'));
  await h.session.restart();
  old.commands.find(item => item.command.cmd === 'export_pdf').reply({ reply: 'export_pdf', job_id: 1 });
  assert.equal(await exporting, undefined);
  assert.equal(old.listenerCount('event'), 1);
});

test('reopening a document cancels its old close read without discarding new edits', async t => {
  for (const failedRead of [false, true]) {
    const h = harness(t), gate = deferred();
    const doc = { fileName: '/synthetic/main.tex', uri: h.vscode.Uri.file('/synthetic/main.tex'),
      isDirty: true, isClosed: false, getText: () => 'old' };
    h.vscode.workspace.textDocuments.push(doc);
    await h.session.start();
    doc.isClosed = true;
    h.vscode.workspace.textDocuments.length = 0;
    h.io.readFile = () => gate.promise.then(() => { if (failedRead) throw new Error('unreadable'); return 'disk'; });
    const closing = h.session.onDidCloseDocument(doc);
    let reopenedText = 'old';
    const reopened = { ...doc, isClosed: false, getText: () => reopenedText, lineCount: 1,
      lineAt: () => ({ range: { end: { character: 4 } } }), offsetAt: pos => pos.character };
    h.vscode.workspace.textDocuments.push(reopened);
    h.session.onDidOpenDocument(reopened);
    reopenedText = 'old!';
    h.session.onDidChangeDocument({ document: reopened, contentChanges: [{ rangeOffset: 3, rangeLength: 0, text: '!' }] });
    const sent = h.processes[0].commands.length;
    gate.resolve();
    await closing;
    assert.equal(h.session.shadows.get('main.tex').text, reopened.getText());
    assert.equal(h.processes[0].commands.length, sent);
  }
});

test('a watcher read cannot replace a file opened in the editor while the read was pending', async t => {
  const h = harness(t), gate = deferred();
  h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
  h.io.readFile = () => gate.promise;
  await h.session.start();
  const reading = h.watchers[0].change(h.vscode.Uri.file('/synthetic/part.tex'));
  await tick();
  const doc = { fileName: '/synthetic/part.tex', uri: h.vscode.Uri.file('/synthetic/part.tex'),
    isDirty: true, isClosed: false, getText: () => 'unsaved editor text' };
  h.vscode.workspace.textDocuments.push(doc);
  h.session.onDidOpenDocument(doc);
  gate.resolve('disk text');
  await reading;
  assert.equal(h.processes[0].commands.length, 1);
  assert.equal(h.processes[0].commands[0].command.text, doc.getText());
});

test('close and watcher reads share freshness in either start and completion order', async t => {
  for (const closeFirst of [false, true]) for (const olderFirst of [false, true]) {
    const h = harness(t), first = deferred(), second = deferred();
    let text = 'unsaved editor text', reads = 0;
    const doc = { fileName: '/synthetic/part.tex', uri: h.vscode.Uri.file('/synthetic/part.tex'),
      isDirty: true, isClosed: false, getText: () => text, lineCount: 1,
      lineAt: () => ({ range: { end: { character: text.length } } }), offsetAt: pos => pos.character };
    h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
    h.io.readFile = () => ++reads === 1 ? first.promise : second.promise;
    await h.session.start();
    const close = () => {
      doc.isClosed = false;
      h.vscode.workspace.textDocuments.push(doc);
      h.session.onDidOpenDocument(doc);
      h.processes[0].commands.length = 0;
      doc.isClosed = true;
      h.vscode.workspace.textDocuments.length = 0;
      return h.session.onDidCloseDocument(doc);
    };
    const change = () => h.watchers[0].change(doc.uri);
    const older = closeFirst ? close() : change();
    await until(() => reads === 1);
    const newer = closeFirst ? change() : close();
    await until(() => reads === 2);
    if (olderFirst) {
      first.resolve('obsolete disk text');
      await older;
      assert.equal(h.processes[0].commands.length, 0, 'a superseded read cannot publish while its replacement is pending');
    }
    second.resolve('latest disk text');
    await newer;
    first.resolve('obsolete disk text');
    await older;
    assert.deepEqual(h.processes[0].commands.map(({ command }) => command.text), ['latest disk text']);
    assert.equal(h.session.diskTexts.get('part.tex'), 'latest disk text');
    assert.equal(h.session.shadows.has('part.tex'), false, 'a superseded close must not leave its shadow behind');
    text = 'latest disk text';
    doc.isClosed = false;
    h.vscode.workspace.textDocuments.push(doc);
    h.session.onDidOpenDocument(doc);
    assert.equal(h.session.shadows.get('part.tex').text, text);
    const end = text.length;
    text += '!';
    h.session.onDidChangeDocument({ document: doc, contentChanges: [{ rangeOffset: end, rangeLength: 0, text: '!' }] });
    assert.equal(h.session.shadows.get('part.tex').text, text);
    assert.equal(h.processes[0].commands.at(-1).command.cmd, 'edit');
    assert.equal(h.processes[0].commands.at(-1).command.text, '!');
  }
});

test('failed close and watcher reads cannot overwrite or erase a newer delivery', async t => {
  for (const failedClose of [false, true]) {
    const h = harness(t), gate = deferred();
    const doc = { fileName: '/synthetic/part.tex', uri: h.vscode.Uri.file('/synthetic/part.tex'),
      isDirty: true, isClosed: false, getText: () => 'unsaved editor text' };
    h.vscode.workspace.textDocuments.push(doc);
    await h.session.start();
    h.processes[0].commands.length = 0;
    doc.isClosed = true;
    h.vscode.workspace.textDocuments.length = 0;
    h.io.readFile = () => gate.promise.then(() => {
      if (failedClose) throw new Error('old close read failed');
      return 'obsolete disk text';
    });
    const closing = h.session.onDidCloseDocument(doc);
    h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
    h.io.readFile = async () => {
      if (!failedClose) throw Object.assign(new Error('newer file was deleted'), { code: 'ENOENT' });
      return 'latest disk text';
    };
    await h.watchers[0].change(doc.uri);
    const delivered = h.session.diskTexts.get('part.tex');
    gate.resolve();
    await closing;
    assert.equal(h.session.diskTexts.get('part.tex'), delivered, 'the obsolete close cannot erase a newer result');
    assert.deepEqual(h.processes[0].commands.map(({ command }) => command.cmd), failedClose ? ['set_document'] : ['remove_document']);
    assert.equal(h.processes[0].commands[0].command.text, failedClose ? 'latest disk text' : undefined);
    assert.equal(h.session.shadows.has('part.tex'), false);
    h.io.readFile = async () => 'recovered disk text';
    await h.watchers[0].change(doc.uri);
    assert.equal(h.processes[0].commands.at(-1).command.text, 'recovered disk text');
    assert.equal(h.session.diskTexts.get('part.tex'), 'recovered disk text');
  }
});

test('a watcher replacing a close restores disk text even if its timestamp or cached text predates editing', async t => {
  for (const oldTimestamp of [false, true]) {
    const h = harness(t), gate = deferred();
    await h.session.start();
    h.session.diskTexts.set('part.tex', 'saved disk text');
    const doc = { fileName: '/synthetic/part.tex', uri: h.vscode.Uri.file('/synthetic/part.tex'),
      isDirty: true, isClosed: false, getText: () => 'unsaved editor text' };
    h.vscode.workspace.textDocuments.push(doc);
    h.session.onDidOpenDocument(doc);
    h.processes[0].commands.length = 0;
    doc.isClosed = true;
    h.vscode.workspace.textDocuments.length = 0;
    h.io.readFile = () => gate.promise;
    const closing = h.session.onDidCloseDocument(doc);
    h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: oldTimestamp ? 0 : Date.now() + 1000 });
    h.io.readFile = async () => 'saved disk text';
    await h.watchers[0].change(doc.uri);
    assert.deepEqual(h.processes[0].commands.map(({ command }) => command.text), ['saved disk text']);
    gate.resolve('obsolete disk text');
    await closing;
    assert.equal(h.session.diskTexts.get('part.tex'), 'saved disk text');
    assert.equal(h.processes[0].commands.length, 1);
  }
});

test('reopening a clean main during a close restores editor text and a second close owns its read', async t => {
  for (const olderFirst of [false, true]) {
    const h = harness(t), first = deferred(), second = deferred();
    const doc = { fileName: '/synthetic/main.tex', uri: h.vscode.Uri.file('/synthetic/main.tex'),
      isDirty: true, isClosed: false, getText: () => 'discarded unsaved text' };
    h.vscode.workspace.textDocuments.push(doc);
    await h.session.start();
    h.processes[0].commands.length = 0;
    doc.isClosed = true;
    h.vscode.workspace.textDocuments.length = 0;
    h.io.readFile = () => first.promise;
    const older = h.session.onDidCloseDocument(doc);
    const reopened = { ...doc, isDirty: false, isClosed: false, getText: () => 'reopened saved text' };
    h.vscode.workspace.textDocuments.push(reopened);
    h.session.onDidOpenDocument(reopened);
    assert.equal(h.session.shadows.get('main.tex').text, reopened.getText());
    assert.deepEqual(h.processes[0].commands.map(({ command }) => command.text), ['reopened saved text']);
    reopened.isClosed = true;
    h.vscode.workspace.textDocuments.length = 0;
    h.io.readFile = () => second.promise;
    const newer = h.session.onDidCloseDocument(reopened);
    if (olderFirst) { first.resolve('obsolete disk text'); await older; }
    second.resolve('latest disk text');
    await newer;
    first.resolve('obsolete disk text');
    await older;
    assert.deepEqual(h.processes[0].commands.map(({ command }) => command.text), ['reopened saved text', 'latest disk text']);
    assert.equal(h.session.diskTexts.get('main.tex'), 'latest disk text');
    assert.equal(h.session.shadows.has('main.tex'), false);
    const unchanged = { ...doc, isDirty: false, isClosed: false, getText: () => 'latest disk text' };
    h.vscode.workspace.textDocuments.push(unchanged);
    h.session.onDidOpenDocument(unchanged);
    assert.equal(h.processes[0].commands.length, 2, 'an unchanged clean main must not be resent on reopen');
  }
});

test('a failed close retains the engine text so reopening or an old-timestamp watcher can recover', async t => {
  for (const reopen of [false, true]) {
    const h = harness(t);
    const doc = { fileName: '/synthetic/main.tex', uri: h.vscode.Uri.file('/synthetic/main.tex'),
      isDirty: true, isClosed: false, getText: () => 'unsaved editor text' };
    h.vscode.workspace.textDocuments.push(doc);
    await h.session.start();
    h.processes[0].commands.length = 0;
    doc.isClosed = true;
    h.vscode.workspace.textDocuments.length = 0;
    h.io.readFile = async () => { throw new Error('temporarily unreadable'); };
    await h.session.onDidCloseDocument(doc);
    assert.equal(h.session.diskTexts.get('main.tex'), 'unsaved editor text');
    assert.equal(h.session.shadows.has('main.tex'), false);
    if (reopen) {
      const reopened = { ...doc, isClosed: false, isDirty: false, getText: () => 'saved disk text' };
      h.vscode.workspace.textDocuments.push(reopened);
      h.session.onDidOpenDocument(reopened);
      assert.equal(h.session.shadows.get('main.tex').text, 'saved disk text');
    } else {
      h.io.readFile = async () => 'saved disk text';
      h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: 0 });
      await h.watchers[0].change(doc.uri);
      assert.equal(h.session.diskTexts.get('main.tex'), 'saved disk text');
    }
    assert.deepEqual(h.processes[0].commands.map(({ command }) => command.text), ['saved disk text']);
  }
});

test('only the latest watcher read for a file can reach the engine, in either completion order', async t => {
  for (const olderFirst of [false, true]) {
    const h = harness(t), first = deferred(), second = deferred();
    let reads = 0;
    h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
    h.io.readFile = () => ++reads === 1 ? first.promise : second.promise;
    await h.session.start();
    const change = () => h.watchers[0].change(h.vscode.Uri.file('/synthetic/part.tex'));
    const older = change();
    await until(() => reads === 1);
    const newer = change();
    await until(() => reads === 2);
    if (olderFirst) {
      first.resolve('older disk content');
      await older;
      assert.equal(h.processes[0].commands.length, 0, 'an older read cannot publish while the latest read is pending');
    }
    second.resolve('latest disk content');
    await newer;
    first.resolve('older disk content');
    await older;
    assert.deepEqual(h.processes[0].commands.map(({ command }) => command.text), ['latest disk content']);
    assert.equal(h.session.diskTexts.get('part.tex'), 'latest disk content');
  }
});

test('a late initial stat cannot start another read after a newer watcher event completes', async t => {
  const h = harness(t), firstStat = deferred();
  const stat = { isDirectory: () => false, mtimeMs: Date.now() + 1000 };
  let stats = 0, reads = 0;
  h.io.stat = () => ++stats === 1 ? firstStat.promise : Promise.resolve(stat);
  h.io.readFile = async () => { reads++; return 'latest disk content'; };
  await h.session.start();
  const change = () => h.watchers[0].change(h.vscode.Uri.file('/synthetic/part.tex'));
  const older = change();
  await until(() => stats === 1);
  await change();
  firstStat.resolve(stat);
  await older;
  assert.equal(reads, 1, 'an obsolete event must stop before reading the file');
  assert.deepEqual(h.processes[0].commands.map(({ command }) => command.text), ['latest disk content']);
  assert.equal(h.session.diskTexts.get('part.tex'), 'latest disk content');
});

test('a newer failed or deleted input invalidates pending reads and a later event can recover', async t => {
  for (const deleted of [false, true]) {
    const h = harness(t), first = deferred();
    const stat = { isDirectory: () => false, mtimeMs: Date.now() + 1000 };
    let reads = 0;
    h.io.stat = async () => stat;
    h.io.readFile = () => { reads++; return first.promise; };
    await h.session.start();
    h.session.diskTexts.set('part.tex', 'previously delivered content');
    const change = () => h.watchers[0].change(h.vscode.Uri.file('/synthetic/part.tex'));
    const older = change();
    await until(() => reads === 1);
    const error = Object.assign(new Error('synthetic unreadable input'), { code: deleted ? 'ENOENT' : 'EACCES' });
    h.io.readFile = async () => { throw error; };
    if (deleted) h.io.stat = async () => { throw error; };
    await change();
    first.resolve('obsolete disk content');
    await older;
    assert.deepEqual(h.processes[0].commands.map(({ command }) => command.cmd), deleted ? ['remove_document'] : [],
      'a newer deletion removes the buffer; neither failure may revive an older read');
    assert.equal(h.session.diskTexts.get('part.tex'), deleted ? undefined : 'previously delivered content');
    h.processes[0].commands.length = 0;
    h.io.stat = async () => stat;
    h.io.readFile = async () => 'recovered disk content';
    await change();
    assert.deepEqual(h.processes[0].commands.map(({ command }) => command.text), ['recovered disk content']);
    assert.equal(h.session.diskTexts.get('part.tex'), 'recovered disk content');
  }
});

test('overlapping watcher reads for different files remain independent', async t => {
  const h = harness(t), first = deferred(), second = deferred();
  let reads = 0;
  h.io.stat = async () => ({ isDirectory: () => false, mtimeMs: Date.now() + 1000 });
  h.io.readFile = file => { reads++; return file.endsWith('/first.tex') ? first.promise : second.promise; };
  await h.session.start();
  const older = h.watchers[0].change(h.vscode.Uri.file('/synthetic/first.tex'));
  const newer = h.watchers[0].change(h.vscode.Uri.file('/synthetic/second.tex'));
  await until(() => reads === 2);
  second.resolve('second file');
  await newer;
  first.resolve('first file');
  await older;
  assert.deepEqual(h.processes[0].commands.map(({ command }) => [command.path, command.text]),
    [['second.tex', 'second file'], ['first.tex', 'first file']]);
  assert.equal(h.session.diskTexts.get('first.tex'), 'first file');
  assert.equal(h.session.diskTexts.get('second.tex'), 'second file');
});

test('literal parent inputs use the current sibling editor without expanding the snapshot root', async t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rtex-shared-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const book = path.join(dir, 'book');
  fs.mkdirSync(book);
  fs.mkdirSync(path.join(dir, 'parts'));
  fs.mkdirSync(path.join(book, 'p0'));
  const h = harness(t, book);
  const main = standalone.replace('Example.', 'Head. \\input{../parts/unit}\nTail.');
  fs.writeFileSync(h.session.mainFile, main);
  const chapter = editor(h, '../parts/unit.tex', 'draft', true);
  const other = editor(h, '../parts/other.tex', 'unrelated', true);
  fs.writeFileSync(chapter.fileName, 'disk');
  const doc = editor(h, 'main.tex', main);
  await h.session.start();
  const alias = h.session.relPath(chapter);
  assert.equal(h.session.projectRoot, book);
  assert.equal(h.session.relPath(other), undefined);
  assert.ok(alias && !alias.includes('..') && !alias.startsWith('p0/'));
  const cmds = h.processes[0].commands.map(e => e.command);
  assert.equal(cmds.find(c => c.path === alias)?.text, 'draft');
  const mapped = cmds.find(c => c.path === 'main.tex')?.text;
  assert.equal(mapped, main.replace('../parts/unit', alias.slice(0, -4)));
  assert.equal(mapped.length, main.length);
  doc.insert(main.indexOf('Tail'), 'New ');
  chapter.insert(0, 'Current ');
  const edits = h.processes[0].commands.filter(e => e.command.cmd === 'edit').map(e => e.command);
  assert.deepEqual(edits.map(c => [c.path, c.start]), [['main.tex', main.indexOf('Tail')], [alias, 0]]);
  // An untouched shared chapter must not turn two keystrokes into a full document reset.
  const at = doc.getText().indexOf('New Tail');
  const pair = [at + 4, at].map(rangeOffset => ({ rangeOffset, rangeLength: 0, text: 'X' }));
  const next = doc.getText().replace('New Tail', 'XNew XTail');
  doc.offsetAt = () => next.length;
  doc.getText = () => next;
  h.session.onDidChangeDocument({ document: doc, contentChanges: pair });
  assert.deepEqual(h.processes[0].commands.slice(-2).map(({ command }) => [command.cmd, command.start]),
    [['edit', at + 4], ['edit', at]]);
  assert.equal(fs.readFileSync(chapter.fileName, 'utf8'), 'disk');
});

test('a shared chapter uses the on-disk spelling when input capitalization differs', async t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rtex-capital-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const book = path.join(dir, 'book');
  fs.mkdirSync(book);
  fs.mkdirSync(path.join(dir, 'parts'));
  const h = harness(t, book);
  const main = standalone.replace('Example.', '\\input{../PARTS/unit}');
  fs.writeFileSync(h.session.mainFile, main);
  editor(h, 'main.tex', main);
  const chapter = editor(h, '../parts/Unit.tex', 'draft', true);
  fs.writeFileSync(chapter.fileName, 'disk');
  await h.session.start();
  const alias = h.session.relPath(chapter);
  if (!fs.existsSync(path.join(dir, 'PARTS', 'unit.tex'))) {
    assert.equal(alias, undefined, 'a different path on a case-sensitive volume must stay separate');
    return;
  }
  assert.ok(alias);
  const commands = h.processes[0].commands;
  assert.equal(commands.find(e => e.command.path === alias)?.command.text, 'draft');
  chapter.insert(0, 'new ');
  assert.equal(commands.at(-1).command.path, alias);
  assert.equal(commands.at(-1).command.cmd, 'edit');
});

test('parent references never request unrelated, commented, symlinked or untrusted inputs', async t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rtex-shared-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const book = path.join(dir, 'book');
  fs.mkdirSync(book);
  fs.writeFileSync(path.join(dir, 'secret.tex'), 'private');
  fs.symlinkSync(path.join(dir, 'secret.tex'), path.join(dir, 'alias.tex'));
  for (const trusted of [false, true]) {
    const h = harness(t, book);
    h.vscode.workspace.isTrusted = trusted;
    const main = standalone.replace('Example.', trusted
      ? ['verbatim', 'lstlisting', 'minted'].map(env => '\\begin{' + env + '}\n\\input{../secret}\n\\end{' + env + '}\n').join('') +
        '% \\input{../secret}\n\\input{../alias}\n\\input{../../secret}\n\\input{../notes.bib}' : '\\input{../secret}');
    fs.writeFileSync(h.session.mainFile, main);
    editor(h, 'main.tex', main);
    await h.session.start();
    assert.equal(h.processes[0].commands.some(e => e.command.path !== 'main.tex'), false);
  }
});

test('a newly referenced sibling is watched only by name and survives deletion and recreation', async t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rtex-shared-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const book = path.join(dir, 'book');
  fs.mkdirSync(book);
  fs.mkdirSync(path.join(dir, 'parts'));
  const h = harness(t, book);
  const file = path.join(dir, 'parts', 'unit.tex');
  const uri = h.vscode.Uri.file(file);
  fs.writeFileSync(h.session.mainFile, standalone);
  const main = editor(h, 'main.tex', standalone);
  await h.session.start();
  main.insert(standalone.indexOf('Example.'), '\\input{../parts/unit}');
  const watcher = h.watchers.at(-1);
  const commands = h.processes[0].commands;
  const mapped = commands.at(-1).command.text;
  const alias = mapped.match(/input\{(\w+\/parts\/unit)\}/)?.[1] + '.tex';
  assert.ok(alias.endsWith('/unit.tex'));
  commands.length = 0;
  fs.writeFileSync(file, 'first');
  await watcher.create(uri);
  fs.unlinkSync(file);
  await watcher.delete(uri);
  fs.writeFileSync(file, 'again');
  fs.utimesSync(file, new Date(0), new Date(0));
  await watcher.create(uri);
  assert.deepEqual(commands.map(({ command }) => [command.path, command.cmd, command.text]),
    [[alias, 'set_document', 'first'], [alias, 'remove_document', undefined], [alias, 'set_document', 'again']]);
  main.insert(standalone.indexOf('Example.'), '%');
  assert.equal(watcher.disposed, true);
  assert.equal(h.session.relPath(editor(h, '../parts/unit.tex', 'independent')), undefined);
});
