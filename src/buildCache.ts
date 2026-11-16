// Retention for extension-owned build directories; source snapshots remain engine-owned.
import { execFile } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { constants, promises as fs } from 'node:fs';
import * as path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';

const EXTENSION = 'hengmamath.realtime-tex-enhanced';
const CACHE_ID = /^[a-f0-9]{64}$/;
const USED = '.rtex-cache-used';
const RETENTION = 30 * 24 * 60 * 60 * 1000;
const execute = promisify(execFile);

export interface CacheLease { release(): Promise<void> }

async function directory(dir: string): Promise<boolean> {
  try {
    return (await fs.lstat(dir)).isDirectory() && await fs.realpath(dir) === path.resolve(dir);
  } catch { return false; }
}

/** VS Code's storage for this extension only, including previously opened workspaces. */
export async function discoverBuildCacheRoots(storage: string | undefined, globalStorage: string): Promise<string[]> {
  const bases = new Set([storage, globalStorage].filter((p): p is string => !!p && path.basename(p) === EXTENSION));
  const workspaces = storage && path.basename(path.dirname(path.dirname(storage))) === 'workspaceStorage'
    ? path.dirname(path.dirname(storage))
    : path.basename(path.dirname(globalStorage)) === 'globalStorage'
      ? path.join(path.dirname(path.dirname(globalStorage)), 'workspaceStorage') : undefined;
  if (workspaces && await directory(workspaces)) {
    for (const entry of await fs.readdir(workspaces, { withFileTypes: true })) {
      const workspace = path.join(workspaces, entry.name);
      if (entry.isDirectory() && await directory(workspace)) bases.add(path.join(workspace, EXTENSION));
    }
  }
  const roots: string[] = [];
  for (const base of bases) {
    const root = path.join(base, 'build');
    if (await directory(base) && await directory(root)) roots.push(root);
  }
  return roots;
}

async function markUsed(cache: string, now = Date.now()): Promise<void> {
  const file = await fs.open(path.join(cache, USED), constants.O_WRONLY | constants.O_CREAT | constants.O_NOFOLLOW | constants.O_NONBLOCK, 0o600);
  try {
    if (!(await file.stat()).isFile()) throw new Error('Cache usage marker is not a regular file');
    await file.utimes(new Date(now), new Date(now));
  } finally { await file.close(); }
}

function alive(pid: number): boolean {
  if (!Number.isSafeInteger(pid) || pid <= 0 || pid > 2147483647) return true;
  try { process.kill(pid, 0); return true; }
  catch (error) { return (error as NodeJS.ErrnoException).code !== 'ESRCH'; }
}

function control(root: string, id: string, kind: 'active' | 'cleaning', pid = process.pid): string {
  return path.join(root, `.rtex-cache-${id}.${kind}.${pid}.${randomUUID()}`);
}

async function controls(root: string, id: string, kind: 'active' | 'cleaning') {
  const prefix = `.rtex-cache-${id}.${kind}.`;
  let live = false;
  const dead: string[] = [];
  for (const entry of await fs.readdir(root, { withFileTypes: true })) {
    if (!entry.name.startsWith(prefix)) continue;
    const match = /^([1-9]\d*)\.[a-f0-9-]{36}$/.exec(entry.name.slice(prefix.length));
    if (!entry.isFile() || !match || alive(Number(match[1]))) live = true;
    else dead.push(path.join(root, entry.name));
  }
  return { live, dead };
}

async function waitForCleaners(root: string, id: string): Promise<void> {
  const deadline = Date.now() + 30000;
  for (;;) {
    const cleaning = await controls(root, id, 'cleaning');
    for (const stale of cleaning.dead) await fs.rm(stale, { force: true });
    if (!cleaning.live) return;
    if (Date.now() >= deadline) throw new Error('Build cache cleanup is still finishing; retry opening the preview');
    await delay(25);
  }
}

async function preserved(root: string, id: string): Promise<boolean> {
  for (const name of ['.rtex-cache-preserved', `.rtex-cache-${id}.preserved`]) {
    try { await fs.lstat(path.join(root, name)); return true; }
    catch (error) { if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error; }
  }
  return false;
}

function inside(parent: string, child: string): boolean {
  const relative = path.relative(parent, child);
  return relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative);
}

async function resolveCustomPath(dir: string): Promise<string> {
  try { return await fs.realpath(dir); }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error;
    const parent = path.dirname(dir);
    return parent === dir ? dir : path.join(await resolveCustomPath(parent), path.basename(dir));
  }
}

/** Once an owned cache is repurposed as a custom location, automatic deletion stays disabled. */
export async function preserveCustomBuildCaches(roots: readonly string[], custom: string): Promise<void> {
  // Resolve links before collapsing '..', preserving the engine's filesystem path.
  custom = await resolveCustomPath(path.isAbsolute(custom) ? custom : process.cwd() + path.sep + custom);
  for (const root of roots) {
    if (!await directory(root)) continue;
    const id = inside(custom, root) ? undefined : path.relative(root, custom).split(path.sep)[0];
    if (id !== undefined && (!inside(root, custom) || !CACHE_ID.test(id))) continue;
    const marker = path.join(root, id ? `.rtex-cache-${id}.preserved` : '.rtex-cache-preserved');
    await fs.writeFile(marker, '', { flag: 'wx' }).catch(error => { if (error.code !== 'EEXIST') throw error; });
    const ids = id ? [id] : (await fs.readdir(root)).flatMap(name => {
      const match = /^\.rtex-cache-([a-f0-9]{64})\.cleaning\./.exec(name);
      return match ? [match[1]] : [];
    });
    for (const candidate of new Set(ids)) await waitForCleaners(root, candidate);
  }
}

/** Publish protection before checking for cleaners; cleaners publish before checking users. */
export async function holdBuildCache(root: string, cache: string): Promise<CacheLease | undefined> {
  const id = path.basename(cache);
  if (!CACHE_ID.test(id) || path.dirname(path.resolve(cache)) !== path.resolve(root)) return;
  await fs.mkdir(root, { recursive: true });
  if (!await directory(root)) return;
  const lease = control(root, id, 'active');
  await fs.writeFile(lease, '', { flag: 'wx' });
  try {
    await waitForCleaners(root, id);
    await fs.mkdir(cache, { recursive: true });
    if (!await directory(cache)) { await fs.rm(lease, { force: true }); return; }
    await markUsed(cache);
  } catch (error) {
    await fs.rm(lease, { force: true });
    throw error;
  }
  let released: Promise<void> | undefined;
  return { release: () => released ??= (async () => {
    await markUsed(cache);
    await fs.rm(lease, { force: true });
  })() };
}

async function oldTree(cache: string, cutoff: number): Promise<boolean> {
  const pending = [cache];
  while (pending.length) {
    const file = pending.pop()!;
    const stat = await fs.lstat(file);
    if (Math.max(stat.mtimeMs, stat.ctimeMs) > cutoff) return false;
    if (stat.isDirectory()) for (const name of await fs.readdir(file)) pending.push(path.join(file, name));
  }
  return true;
}

async function legacyCache(cache: string): Promise<boolean> {
  if (!await directory(path.join(cache, 'bg'))) return false;
  for (const slot of ['src', 'src-body-0', 'src-body-1', 'export-src']) {
    const marker = path.join(cache, slot, '.rtex-snapshot-inputs.json');
    try { if (await directory(path.dirname(marker)) && (await fs.lstat(marker)).isFile()) return true; }
    catch { /* An unrecognized cache is retained. */ }
  }
  return false;
}

async function runningProcesses(): Promise<{ pid: number; command: string }[]> {
  const { stdout } = await execute('/bin/ps', ['-axww', '-o', 'pid=,command='], { timeout: 5000, maxBuffer: 8 * 1024 * 1024 });
  return stdout.split('\n').filter(line => line.trim()).map(line => {
    const match = /^\s*(\d+)\s+(.*)$/.exec(line);
    if (!match) throw new Error('Cannot identify a running process');
    return { pid: Number(match[1]), command: match[2] };
  });
}

/** Errors retain the candidate. Never scan project directories or configured build locations. */
export async function pruneBuildCaches(roots: readonly string[], options: {
  now?: number;
  processes?: () => Promise<{ pid: number; command: string }[]>;
} = {}): Promise<number> {
  const now = options.now ?? Date.now();
  const processes = options.processes ?? runningProcesses;
  let removed = 0;
  for (const root of new Set(roots)) {
    if (!await directory(root)) continue;
    let entries;
    try { entries = await fs.readdir(root, { withFileTypes: true }); } catch { continue; }
    for (const entry of entries) {
      if (!entry.isDirectory() || !CACHE_ID.test(entry.name)) continue;
      const cache = path.join(root, entry.name), claim = control(root, entry.name, 'cleaning');
      try {
        if (!await directory(cache)) continue;
        await fs.writeFile(claim, '', { flag: 'wx' });
        if (await preserved(root, entry.name)) continue;
        const users = await controls(root, entry.name, 'active');
        if (users.live) continue;
        if (users.dead.length) {
          // A crashed host has no reliable stop time: begin a fresh retention period.
          await markUsed(cache, now);
          for (const stale of users.dead) await fs.rm(stale, { force: true });
          continue;
        }
        let marker;
        try { marker = await fs.lstat(path.join(cache, USED)); }
        catch (error) {
          if ((error as NodeJS.ErrnoException).code === 'ENOENT' && await legacyCache(cache)) await markUsed(cache, now);
          continue;
        }
        if (!marker.isFile() || !await oldTree(cache, now - RETENTION)) continue;
        // Also recognize older extension instances and orphaned TeX processes without leases.
        const unleased = (await processes()).filter(proc => proc.command.includes(cache));
        if (unleased.length) {
          for (const proc of unleased) await fs.writeFile(control(root, entry.name, 'active', proc.pid), '', { flag: 'wx' });
          continue;
        }
        if (!await directory(cache) || !await oldTree(cache, now - RETENTION)) continue;
        if (await preserved(root, entry.name)) continue;
        const latest = await controls(root, entry.name, 'active');
        if (latest.live || latest.dead.length) continue;
        await fs.rm(cache, { recursive: true, force: true });
        removed++;
      } catch { /* An uncertain owner, timestamp or process list must never authorize deletion. */ }
      finally { await fs.rm(claim, { force: true }).catch(() => undefined); }
    }
  }
  return removed;
}
