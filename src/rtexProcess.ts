// The `rtex serve` child process: JSON lines in, events and in-order replies out.
// No vscode imports, so it can be driven from plain node scripts and tests.
import { ChildProcessWithoutNullStreams, spawn } from 'child_process';
import { EventEmitter } from 'events';
import * as readline from 'readline';
import type { Command, Reply, RtexEvent } from './protocol';

export interface RtexProcessOptions {
  serverPath: string;
  projectRoot: string;
  mainFile: string;
  buildDir?: string;
  /** More `rtex serve` options (e.g. --eligibility). */
  extraArgs?: string[];
  env?: NodeJS.ProcessEnv;
}

export interface ExitInfo {
  code: number | null;
  signal: NodeJS.Signals | null;
  /** Spawn failure (e.g. ENOENT when the binary is missing). */
  error?: NodeJS.ErrnoException;
  /** Last lines the process wrote to stderr. */
  stderrTail: string[];
  /** True when the exit was requested with `stop()`. */
  requested: boolean;
}

interface Pending {
  edit?: Edit;
  prior?: ProofEdits;
  resolve(r: Reply): void;
  reject(e: Error): void;
}

type Edit = Extract<Command, {cmd: 'edit'}>;

interface ProofEdits {
  editId: number;
  parId: number;
  path: string;
  deleting: boolean;
  left: number;
  right: number;
}

// A proof is typeset as one unit. Feeding it faster than it can finish invalidates
// every in-flight result. Only pace small edits between known cursors in that proof.
function keystroke(cmd: Command): cmd is Edit {
  return cmd.cmd === 'edit' && cmd.end - cmd.start <= 4 && cmd.text.length <= 2 && !/[\r\n]/.test(cmd.text);
}

function includeEdit(proof: ProofEdits, edit: Edit): void {
  // Offsets are sequential. An insertion at the left cursor also shifts the right one.
  proof.left = Math.min(proof.left, edit.start);
  proof.right = Math.max(proof.right, edit.end) + Buffer.byteLength(edit.text) - (edit.end - edit.start);
}

export class RtexProcess extends EventEmitter {
  private child: ChildProcessWithoutNullStreams | undefined;
  private pending: Pending[] = [];
  private longProofs = new Set<number>();
  private completedEdit = 0;
  private proof?: ProofEdits;
  private held: Edit[] = [];
  private deadline?: ReturnType<typeof setTimeout>;
  private stderrTail: string[] = [];
  private stopping = false;
  private exited = false;

  constructor(private readonly opts: RtexProcessOptions) {
    super();
  }

  /** Emits 'event' (RtexEvent), 'stderr' (line), 'exit' (ExitInfo). */
  start(): void {
    const args = ['serve', '--project', this.opts.projectRoot, '--main', this.opts.mainFile];
    if (this.opts.buildDir) args.push('--build', this.opts.buildDir);
    args.push(...(this.opts.extraArgs ?? []));
    const child = spawn(this.opts.serverPath, args, {
      cwd: this.opts.projectRoot,
      env: this.opts.env ?? process.env,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    this.child = child;
    child.stdin.on('error', () => {
      /* reported through 'exit' */
    });
    readline.createInterface({ input: child.stdout, crlfDelay: Infinity }).on('line', (line) => this.onLine(line));
    readline.createInterface({ input: child.stderr, crlfDelay: Infinity }).on('line', (line) => {
      this.stderrTail.push(line);
      if (this.stderrTail.length > 40) this.stderrTail.shift();
      this.emit('stderr', line);
    });
    child.on('error', (error: NodeJS.ErrnoException) => this.finish({ code: null, signal: null, error }));
    child.on('exit', (code, signal) => this.finish({ code, signal }));
  }

  get running(): boolean {
    return this.child !== undefined && !this.exited;
  }

  /** Send a command and wait for its reply. */
  request(cmd: Command): Promise<Reply> {
    return new Promise((resolve, reject) => {
      if (!this.running) {
        reject(new Error('rtex is not running'));
        return;
      }
      const edit = keystroke(cmd) ? cmd : undefined;
      this.pending.push({ edit, resolve, reject });
      const proof = this.proof;
      if (proof && edit && proof.path === edit.path && proof.deleting === !edit.text &&
          edit.start <= proof.right && (edit.start >= proof.left || (proof.deleting && edit.end === proof.left))) {
        this.held.push(edit);
        includeEdit(proof, edit);
        // A large proof can take several hundred ms under load. Bound the wait
        // from the first queued key in case the engine never publishes a result.
        this.deadline ??= setTimeout(() => this.flushProof(), 1000);
        return;
      }
      this.flushProof();
      this.write(cmd);
    });
  }

  /** Send a command; its reply is handed to `onReply` (errors are passed as replies too). */
  send(cmd: Command, onReply?: (r: Reply) => void): void {
    this.request(cmd).then(
      (r) => onReply?.(r),
      () => undefined,
    );
  }

  /** Ask the server to quit; kill it if it has not exited after `graceMs`. */
  stop(graceMs = 2000): Promise<void> {
    return new Promise((resolve) => {
      if (!this.running) {
        resolve();
        return;
      }
      this.stopping = true;
      const child = this.child!;
      const timer = setTimeout(() => child.kill('SIGKILL'), graceMs);
      child.once('exit', () => {
        clearTimeout(timer);
        resolve();
      });
      this.flushProof();
      this.write({ cmd: 'quit' });
      child.stdin.end();
    });
  }

  private flushProof(): void {
    this.proof = undefined;
    if (!this.held.length) return;
    clearTimeout(this.deadline);
    this.deadline = undefined;
    // Keep byte offsets, edit IDs and replies in their original FIFO order.
    for (const cmd of this.held) this.write(cmd);
    this.held.length = 0;
  }

  private write(cmd: Command): void {
    try {
      this.child?.stdin.write(JSON.stringify(cmd) + '\n');
    } catch {
      /* reported through 'exit' */
    }
  }

  private onLine(line: string): void {
    if (!line.trim()) return;
    let msg: Record<string, unknown>;
    try {
      msg = JSON.parse(line);
    } catch {
      this.emit('stderr', `unparsable output: ${line.slice(0, 200)}`);
      return;
    }
    if (typeof msg.event === 'string') {
      const ev = msg as unknown as RtexEvent;
      if (ev.event === 'LayoutUpdate' || ev.event === 'EngineState') {
        this.flushProof();
        // A failed pass leaves the previous layout in use. Ready may arrive after it.
        if (ev.event === 'LayoutUpdate' && ev.compile.state !== 'Failed') {
          this.longProofs.clear();
          for (const p of ev.placements) {
            if (p.kind === 'env:proof' && p.fragments.length > 1) this.longProofs.add(p.par_id);
          }
        }
      } else if (ev.event === 'ParagraphUpdate' || ev.event === 'BackgroundScheduled') {
        // An event can precede the edit reply on stdout.
        this.completedEdit = Math.max(this.completedEdit, ev.edit_id);
        if (this.proof?.editId === ev.edit_id) this.flushProof();
      }
      this.emit('event', ev);
    } else if (typeof msg.reply === 'string') {
      const p = this.pending.shift();
      const reply = msg as unknown as Reply;
      if (p?.edit && !this.stopping && reply.reply === 'edit') {
        const {edit_id, outcome, routed} = reply.result;
        if (routed === 'fast' && edit_id > this.completedEdit && outcome.touched.length === 1 &&
            !outcome.removed.length && !outcome.added.length && this.longProofs.has(outcome.touched[0])) {
          const parId = outcome.touched[0], { path, start, text } = p.edit;
          const proof = p.prior?.parId === parId && p.prior.path === path && p.prior.deleting === !text
            ? p.prior : { editId: edit_id, parId, path, deleting: !text, left: start, right: start };
          includeEdit(proof, p.edit);
          proof.editId = edit_id;
          if (this.pending.length) this.pending[0].prior = proof;
          else this.proof = proof;
        }
      }
      p?.resolve(reply);
    }
  }

  private finish(info: { code: number | null; signal: NodeJS.Signals | null; error?: NodeJS.ErrnoException }): void {
    if (this.exited) return;
    this.exited = true;
    clearTimeout(this.deadline);
    this.deadline = undefined;
    this.held.length = 0;
    const err = new Error('rtex exited');
    for (const p of this.pending.splice(0)) p.reject(err);
    const exit: ExitInfo = { ...info, stderrTail: [...this.stderrTail], requested: this.stopping };
    this.emit('exit', exit);
  }
}
