import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { promises as fs } from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { test, type TestContext } from 'node:test';
import { discoverBuildCacheRoots, holdBuildCache, preserveCustomBuildCaches, pruneBuildCaches } from '../src/buildCache';

const DAY = 24 * 60 * 60 * 1000;
const id = 'a'.repeat(64);
const noProcesses = async () => [];
async function fixture(t: TestContext) {
  const temporary = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), 'rtex-cache-test-')));
  t.after(() => fs.rm(temporary, { recursive: true, force: true }));
  const root = path.join(temporary, 'build'), cache = path.join(root, id);
  await fs.mkdir(cache, { recursive: true });
  return { temporary, root, cache, later: Date.now() + 40 * DAY };
}
const exists = async (file: string) => fs.lstat(file).then(() => true, () => false);
async function managed(root: string, cache: string) {
  const lease = await holdBuildCache(root, cache);
  assert.ok(lease);
  await fs.writeFile(path.join(cache, 'synthetic.dat'), 'rebuildable');
  await lease.release();
}

test('only managed caches unused for thirty days are removed', async t => {
  const { root, cache, later } = await fixture(t);
  await managed(root, cache);
  assert.equal(await pruneBuildCaches([root], { now: Date.now(), processes: noProcesses }), 0);
  assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 1);
  assert.equal(await exists(cache), false);
});

test('legacy caches receive a full retention period before their first deletion', async t => {
  const { root, cache, later } = await fixture(t);
  await fs.mkdir(path.join(cache, 'src-body-0'));
  await fs.writeFile(path.join(cache, 'src-body-0', '.rtex-snapshot-inputs.json'), '[]');
  await fs.mkdir(path.join(cache, 'bg'));
  assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 0);
  assert.equal(await pruneBuildCaches([root], { now: later + 29 * DAY, processes: noProcesses }), 0);
  assert.equal(await pruneBuildCaches([root], { now: later + 31 * DAY, processes: noProcesses }), 1);
});

test('each live session protects its cache even when another session releases it', async t => {
  const { root, cache, later } = await fixture(t);
  const first = (await holdBuildCache(root, cache))!, second = (await holdBuildCache(root, cache))!;
  t.after(async () => { await first.release(); await second.release(); });
  await first.release();
  assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 0);
  await second.release();
  assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 1);
});

test('recent nested output keeps an otherwise old stopped cache', async t => {
  const { root, cache, later } = await fixture(t);
  await managed(root, cache);
  await fs.mkdir(path.join(cache, 'bg', 'pass-0'), { recursive: true });
  const log = path.join(cache, 'bg', 'pass-0', 'main.log');
  await fs.writeFile(log, 'synthetic compile');
  await fs.utimes(log, new Date(later), new Date(later));
  assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 0);
});

test('a running process using a legacy build path prevents deletion without a lease', async t => {
  const { root, cache, later } = await fixture(t);
  await managed(root, cache);
  const child = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)', cache], { stdio: 'ignore' });
  t.after(() => { child.kill(); });
  await once(child, 'spawn');
  assert.equal(await pruneBuildCaches([root], { now: later }), 0);
  const exited = once(child, 'exit');
  child.kill();
  await exited;
  assert.equal(await pruneBuildCaches([root], { now: later }), 0, 'recently observed use restarts retention');
  assert.equal(await pruneBuildCaches([root], { now: later + 31 * DAY }), 1);
});

test('a crashed session receives a fresh retention period after its owner exits', async t => {
  const { root, cache, later } = await fixture(t);
  await managed(root, cache);
  const child = spawn(process.execPath, ['-e', ''], { stdio: 'ignore' });
  await once(child, 'exit');
  const stale = path.join(root, `.rtex-cache-${id}.active.${child.pid}.00000000-0000-0000-0000-000000000000`);
  await fs.writeFile(stale, '');
  assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 0);
  assert.equal(await exists(stale), false);
  assert.equal(await pruneBuildCaches([root], { now: later + 29 * DAY, processes: noProcesses }), 0);
  assert.equal(await pruneBuildCaches([root], { now: later + 31 * DAY, processes: noProcesses }), 1);
});

test('an observed unleased process must stop before its retention period begins', async t => {
  const { root, cache, later } = await fixture(t);
  await managed(root, cache);
  const child = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { stdio: 'ignore' });
  t.after(() => { child.kill(); });
  await once(child, 'spawn');
  const processes = async () => [{ pid: child.pid!, command: `rtex serve --build ${cache}` }];
  assert.equal(await pruneBuildCaches([root], { now: later, processes }), 0);
  assert.equal(await pruneBuildCaches([root], { now: later + 29 * DAY, processes }), 0);
  const exited = once(child, 'exit');
  child.kill();
  await exited;
  const stopObserved = later + 31 * DAY;
  assert.equal(await pruneBuildCaches([root], { now: stopObserved, processes: noProcesses }), 0);
  assert.equal(await pruneBuildCaches([root], { now: stopObserved + 29 * DAY, processes: noProcesses }), 0);
  assert.equal(await pruneBuildCaches([root], { now: stopObserved + 31 * DAY, processes: noProcesses }), 1);
});

test('explicit custom paths permanently exclude overlapping default caches', async t => {
  for (const location of ['same', 'descendant', 'ancestor', 'symlink', 'symlink-descendant', 'symlink-parent']) {
    const { temporary, root, cache, later } = await fixture(t);
    await managed(root, cache);
    const alias = path.join(temporary, 'custom-link');
    const custom = location === 'same' ? cache : location === 'descendant' ? path.join(cache, 'custom')
      : location === 'symlink' ? alias : location === 'symlink-descendant' ? path.join(alias, 'not-created-yet')
      : location === 'symlink-parent' ? `${alias}/../${id}` : temporary;
    if (location === 'symlink-parent') {
      await fs.mkdir(path.join(root, 'hop'));
      await fs.symlink(path.join(root, 'hop'), alias);
    } else if (location.startsWith('symlink')) await fs.symlink(cache, alias);
    await preserveCustomBuildCaches([root], custom);
    await preserveCustomBuildCaches([root], custom);
    assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 0, location);
    assert.equal(await fs.readFile(path.join(cache, 'synthetic.dat'), 'utf8'), 'rebuildable');
  }
});

test('custom protection waits for a concurrent cleaner and excludes only the overlapping cache', async t => {
  const { root, cache, later } = await fixture(t);
  await managed(root, cache);
  const other = path.join(root, 'b'.repeat(64));
  await managed(root, other);
  let resume!: () => void, inspected!: () => void;
  const gate = new Promise<void>(resolve => { resume = resolve; });
  const started = new Promise<void>(resolve => { inspected = resolve; });
  const pruning = pruneBuildCaches([root], { now: later, processes: async () => { inspected(); await gate; return []; } });
  await started;
  let protectedCustom = false;
  const protection = preserveCustomBuildCaches([root], cache).then(() => { protectedCustom = true; });
  for (let n = 0; n < 50; n++) {
    if ((await fs.readdir(root)).some(name => name.endsWith('.preserved'))) break;
    await new Promise(resolve => setTimeout(resolve, 5));
  }
  assert.equal(protectedCustom, false);
  resume();
  assert.equal(await pruning, 1);
  await protection;
  assert.equal(await exists(cache), true);
  assert.equal(await exists(other), false);
});

test('output refreshed during the final process check prevents deletion', async t => {
  const { root, cache, later } = await fixture(t);
  await managed(root, cache);
  const processes = async () => {
    const output = path.join(cache, 'synthetic.dat');
    await fs.utimes(output, new Date(later), new Date(later));
    return [];
  };
  assert.equal(await pruneBuildCaches([root], { now: later, processes }), 0);
  assert.equal(await exists(cache), true);
});

test('an unavailable process inventory keeps all candidate caches', async t => {
  const { root, cache, later } = await fixture(t);
  await managed(root, cache);
  assert.equal(await pruneBuildCaches([root], { now: later, processes: async () => { throw new Error('ps unavailable'); } }), 0);
  assert.equal(await exists(cache), true);
});

test('a new session waits for cleanup and prevents its cache from being removed', async t => {
  const { root, cache, later } = await fixture(t);
  await managed(root, cache);
  let resume!: () => void, inspected!: () => void;
  const gate = new Promise<void>(resolve => { resume = resolve; });
  const started = new Promise<void>(resolve => { inspected = resolve; });
  const pruning = pruneBuildCaches([root], { now: later, processes: async () => { inspected(); await gate; return []; } });
  await started;
  let acquired = false;
  const acquiring = holdBuildCache(root, cache).then(lease => { acquired = true; return lease!; });
  for (let n = 0; n < 50; n++) {
    if ((await fs.readdir(root)).some(name => name.includes('.active.'))) break;
    await new Promise(resolve => setTimeout(resolve, 5));
  }
  assert.equal(acquired, false, 'the engine cannot start while deletion could still be underway');
  resume();
  assert.equal(await pruning, 0);
  const lease = await acquiring;
  assert.equal(await fs.readFile(path.join(cache, 'synthetic.dat'), 'utf8'), 'rebuildable');
  await lease.release();
});

test('unknown directories and symlinked cache roots or candidates are never removed', async t => {
  const { temporary, root, cache, later } = await fixture(t);
  const unknown = path.join(root, 'b'.repeat(64));
  await fs.mkdir(unknown);
  await fs.writeFile(path.join(unknown, 'main.tex'), 'synthetic source');
  const outside = path.join(temporary, 'outside');
  await fs.mkdir(outside);
  await fs.writeFile(path.join(outside, 'keep.tex'), 'original');
  await fs.symlink(outside, path.join(root, 'c'.repeat(64)));
  const rootLink = path.join(temporary, 'linked-build');
  await fs.symlink(root, rootLink);
  await managed(root, cache);
  assert.equal(await pruneBuildCaches([rootLink], { now: later, processes: noProcesses }), 0);
  assert.equal(await holdBuildCache(rootLink, path.join(rootLink, id)), undefined);
  assert.equal(await holdBuildCache(root, outside), undefined, 'custom build locations are not managed');
  assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 1);
  assert.equal(await fs.readFile(path.join(unknown, 'main.tex'), 'utf8'), 'synthetic source');
  assert.equal(await fs.readFile(path.join(outside, 'keep.tex'), 'utf8'), 'original');
});

test('cleanup unlinks nested links without following them into source files', async t => {
  const { temporary, root, cache, later } = await fixture(t);
  await managed(root, cache);
  const source = path.join(temporary, 'source');
  await fs.mkdir(source);
  await fs.writeFile(path.join(source, 'main.tex'), 'original');
  await fs.symlink(source, path.join(cache, 'linked-source'));
  assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 1);
  assert.equal(await fs.readFile(path.join(source, 'main.tex'), 'utf8'), 'original');
});

test('a symlinked usage marker cannot modify or authorize removal of a source file', async t => {
  const { temporary, root, cache, later } = await fixture(t);
  const original = path.join(temporary, 'main.tex');
  await fs.writeFile(original, 'original');
  const before = await fs.stat(original);
  await fs.symlink(original, path.join(cache, '.rtex-cache-used'));
  await assert.rejects(holdBuildCache(root, cache));
  assert.equal(await pruneBuildCaches([root], { now: later, processes: noProcesses }), 0);
  assert.equal((await fs.stat(original)).mtimeMs, before.mtimeMs);
  assert.equal(await fs.readFile(original, 'utf8'), 'original');
});

test('storage discovery stays within this extension and skips linked workspaces', async t => {
  const { temporary } = await fixture(t);
  const extension = 'hengmamath.realtime-tex-enhanced';
  const global = path.join(temporary, 'globalStorage', extension);
  const current = path.join(temporary, 'workspaceStorage', 'one', extension);
  const other = path.join(temporary, 'workspaceStorage', 'two', extension);
  const unrelated = path.join(temporary, 'workspaceStorage', 'two', 'another.extension');
  for (const base of [global, current, other, unrelated]) await fs.mkdir(path.join(base, 'build'), { recursive: true });
  await fs.symlink(path.dirname(other), path.join(temporary, 'workspaceStorage', 'linked'));
  const roots = await discoverBuildCacheRoots(current, global);
  assert.deepEqual(roots.sort(), [global, current, other].map(base => path.join(base, 'build')).sort());
});
