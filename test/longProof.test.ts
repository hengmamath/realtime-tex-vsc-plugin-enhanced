import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { test } from 'node:test';
import type { Command } from '../src/protocol';
import { RtexProcess } from '../src/rtexProcess';

// Keep the server response under test control. On a fast machine a real proof can
// finish before the second keystroke, leaving the starvation path untested.
function harness(pages = 10) {
  const proc = new RtexProcess({serverPath: '', projectRoot: '', mainFile: 'main.tex'});
  const sent: Command[] = [];
  const child = Object.assign(new EventEmitter(), { stdin: {
    write: (line: string) => sent.push(JSON.parse(line)),
    end: () => child.emit('exit', 0, null),
  } });
  Object.assign(proc, {child});
  const input = (msg: object) => proc['onLine'](JSON.stringify(msg));
  const layout = () => input({event: 'LayoutUpdate', compile: {state: 'Ok'}, placements: [
    {par_id: 4, kind: 'env:proof', fragments: Array.from({length: pages}, (_, page) => ({page: page + 1}))},
  ]});
  layout();
  const reply = (edit_id: number, par = 4) => input({reply: 'edit', result: {edit_id, routed: 'fast',
    outcome: {touched: [par], added: [], removed: []}}});
  const paint = (edit_id: number) => input({event: 'ParagraphUpdate', edit_id, par_id: 4, status: 'ok'});
  const type = (start: number, text: string, path = 'main.tex') =>
    proc.request({cmd: 'edit', path, start, end: start, text});
  return { proc, input, layout, reply, paint, type, sent };
}

test('a busy multi-page proof makes progress during continuous input and writes every UTF-8 edit in order', async () => {
  const h = harness();
  h.type(50, 'a');
  h.reply(1);
  const second = h.type(51, 'é');
  const third = h.type(53, 'c');
  h.paint(0);
  assert.equal(h.sent.length, 1, 'sending immediately makes the server discard the in-flight proof forever');
  h.paint(1);
  assert.deepEqual(h.sent.map(x => x.cmd === 'edit' && [x.start, x.text]), [[50, 'a'], [51, 'é'], [53, 'c']]);
  h.reply(2);
  h.reply(3);
  const replies = await Promise.all([second, third]);
  assert.deepEqual(replies.map(r => r.reply === 'edit' && r.result.edit_id), [2, 3]);
  h.type(54, 'd');
  h.paint(2);
  assert.equal(h.sent.length, 3);
  h.paint(3);
  assert.equal(h.sent.length, 4);
});

test('two cursors in one proof advance together, including the UTF-8 shift of the later cursor', async () => {
  const h = harness();
  // Each VS Code change applies edits in descending offset order.
  h.type(800, 'é'); h.type(50, 'é');
  h.reply(1); h.reply(2);
  const queued = [h.type(804, 'a'), h.type(52, 'a'), h.type(806, 'b'), h.type(53, 'b')];
  h.paint(1);
  assert.equal(h.sent.length, 2);
  h.paint(2);
  assert.deepEqual(h.sent.map(c => c.cmd === 'edit' && c.start), [800, 50, 804, 52, 806, 53]);
  for (let id = 3; id <= 6; id++) h.reply(id);
  assert.deepEqual((await Promise.all(queued)).map(r => r.reply === 'edit' && r.result.edit_id), [3, 4, 5, 6]);
  h.type(808, 'c'); h.type(54, 'c');
  assert.equal(h.sent.length, 6);
  h.proc.send({cmd: 'export_pdf', out: 'main.pdf'});
  assert.deepEqual(h.sent.slice(6).map(c => c.cmd === 'edit' ? c.start : c.cmd), [808, 54, 'export_pdf']);
});

test('backspacing at two proof cursors keeps their shifted byte offsets, changing direction flushes them', () => {
  const h = harness();
  const erase = (start: number, length: number) =>
    h.proc.send({cmd: 'edit', path: 'main.tex', start, end: start + length, text: ''});
  erase(800, 2); erase(50, 2);
  h.reply(1); h.reply(2);
  erase(797, 1); erase(49, 1);
  erase(795, 1); erase(48, 1);
  assert.equal(h.sent.length, 2);
  h.type(48, 'x');
  assert.deepEqual(h.sent.map(c => c.cmd === 'edit' && c.start), [800, 50, 797, 49, 795, 48, 48]);
});

test('edits in separate proofs do not turn the intervening document into one busy proof', () => {
  const h = harness();
  h.input({event: 'LayoutUpdate', compile: {state: 'Ok'}, placements: [4, 8].map(par_id => ({
    par_id, kind: 'env:proof', fragments: [{page: par_id}, {page: par_id + 1}],
  }))});
  h.type(800, 'a'); h.type(50, 'a');
  h.reply(1, 8); h.reply(2);
  h.type(802, 'b'); h.type(51, 'b');
  assert.equal(h.sent.length, 4);
});

test('export, manual recompile, navigation and file switches flush queued proof text first', () => {
  const commands: Command[] = [
    {cmd: 'export_pdf', out: 'main.pdf'}, {cmd: 'request_layout'}, {cmd: 'spans', path: 'main.tex'},
    {cmd: 'set_document', path: 'main.tex', text: 'other'},
    {cmd: 'edit', path: 'other.tex', start: 1, end: 1, text: 'x'},
    {cmd: 'edit', path: 'main.tex', start: 987, end: 987, text: 'x'},
    {cmd: 'edit', path: 'main.tex', start: 2, end: 2, text: '\n'},
    {cmd: 'edit', path: 'main.tex', start: 2, end: 2, text: 'pasted text'},
    {cmd: 'edit', path: 'main.tex', start: 1, end: 2, text: ''},
  ];
  for (const cmd of commands) {
    const h = harness();
    h.type(0, 'u'); h.reply(1); h.type(1, 'v');
    assert.equal(h.sent.length, 1);
    h.proc.send(cmd);
    assert.deepEqual(h.sent.slice(1), [{cmd: 'edit', path: 'main.tex', start: 1, end: 1, text: 'v'}, cmd]);
  }
});

test('a late Ready or a failed compile still uses the previous multi-page placements', () => {
  for (const event of [
    {event: 'EngineState', state: 'Ready'},
    {event: 'LayoutUpdate', compile: {state: 'Failed'}, placements: []},
  ]) {
    const h = harness();
    h.input(event);
    h.type(0, 'a'); h.reply(1); h.type(1, 'b');
    assert.equal(h.sent.length, 1);
    h.paint(1);
    assert.equal(h.sent.length, 2);
    h.input({event: 'LayoutUpdate', compile: {state: 'Ok'}, placements: []});
    h.reply(2); h.type(2, 'c');
    assert.equal(h.sent.length, 3);
  }
});

test('a normal stop forwards outstanding edits before quit', async () => {
  const h = harness();
  h.type(0, 'a'); h.reply(1); h.type(1, 'b');
  await h.proc.stop();
  assert.deepEqual(h.sent.map(cmd => cmd.cmd), ['edit', 'edit', 'quit']);
});

test('an engine exit rejects queued proof edits and cancels the timer', async () => {
  const h = harness();
  h.type(0, 'a'); h.reply(1);
  const held = h.type(1, 'b');
  h.proc['finish']({ code: 1, signal: null });
  await assert.rejects(held, /exited/);
  assert.equal(h.sent.length, 1);
  assert.equal(h.proc['deadline'], undefined);
});

test('late replies, new layouts and ordinary paragraphs never block the next edit', () => {
  const h = harness(1);
  h.type(0, 'a'); h.reply(1); h.type(1, 'b');
  assert.equal(h.sent.length, 2);
  const race = harness();
  race.type(0, 'a'); race.paint(1); race.reply(1); race.type(1, 'b');
  assert.equal(race.sent.length, 2);
  race.reply(2); race.type(2, 'c'); race.layout();
  assert.equal(race.sent.length, 3);
  race.reply(3); race.type(3, 'd');
  race.input({event: 'BackgroundScheduled', edit_id: 3});
  assert.equal(race.sent.length, 4);
});

test('a slow proof can still finish under load, but a lost result cannot block the newest input', async () => {
  const h = harness();
  h.type(0, 'a'); h.reply(1); h.type(1, 'b');
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.equal(h.sent.length, 1, 'a large proof may need several hundred milliseconds');
  h.paint(1);
  assert.equal(h.sent.length, 2);
  h.reply(2); h.type(2, 'c');
  await new Promise(resolve => setTimeout(resolve, 1100));
  assert.equal(h.sent.length, 3);
});
