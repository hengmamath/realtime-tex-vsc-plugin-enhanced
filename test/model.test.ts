import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { DisplayList, Fragment, Line, PageUpdate } from '../src/protocol';
import { cachedPicture, cachedPictureMoves, PreviewModel, reanchor } from '../webview/model';

// coordinates in points, stored in sp
const U = 65536;
const line = (x: number, y: number, extra: Partial<Line> = {}): Line => ({ x: x * U, y: y * U, w: 100 * U, h: 7 * U, d: 2 * U, items: [], ...extra });
const dl = (lines: Line[], kind = 'page'): DisplayList => ({ kind, fonts: {}, lines, other: [], flags: [], width: 0, height: 0, depth: 0, page_width: 600, page_height: 800 });
const page = (n: number, lines: Line[]): PageUpdate => ({ page: n, exact: true, hash: n, dl: dl(lines) });
const frag = (page: number, xs: number[], baselines: number[], first = 1): Fragment => ({
  page,
  first_line: first,
  last_line: first + baselines.length - 1,
  x: xs[0] * U,
  xs: xs.map((v) => v * U),
  baselines: baselines.map((v) => v * U),
  approximate: false,
});

function setup() {
  const m = new PreviewModel();
  m.applyLayout({
    pages: [page(1, [line(10, 100), line(10, 112), line(10, 124)]), page(2, [line(10, 100), line(10, 112)])],
    pagesTotal: 2,
    placements: [
      { par_id: 5, fragments: [frag(1, [10, 10], [112, 124]), frag(2, [10], [100])], lines: 3, kind: 'par' },
      { par_id: 6, fragments: [frag(1, [10], [100])], lines: 1, kind: 'heading:section' },
    ],
    keepFromRevision: null,
  });
  return m;
}

test('a fast update hides the unit rows and places its own rows', () => {
  const m = setup();
  const fast = dl([line(0, 7), line(0, 19), line(0, 31), line(0, 43)], 'paragraph');
  const dirty = m.applyParagraph(5, fast, [frag(1, [10, 10], [112, 124]), frag(2, [10, 10], [100, 112], 3)], 3);
  assert.deepEqual([...dirty].sort(), [1, 2]);
  assert.deepEqual([...m.hiddenLines(1)].sort(), [1, 2]);
  assert.deepEqual([...m.hiddenLines(2)], [0]);
  const rows = m.overlaysOn(2)[0].rows;
  assert.equal(rows.length, 2);
  assert.deepEqual([rows[0].dx, rows[0].dy], [10 * U, (100 - 31) * U]);
});

test('a converged layout drops overlays; a stale one keeps newer ones, re-anchored', () => {
  const m = setup();
  m.applyParagraph(5, dl([line(0, 7)], 'paragraph'), [frag(1, [10], [112])], 3);
  m.applyParagraph(6, dl([line(0, 9)], 'paragraph'), [frag(1, [10], [100])], 5);
  m.applyLayout({ pages: [], pagesTotal: 2, placements: [{ par_id: 6, fragments: [frag(2, [20], [300])], lines: 1, kind: 'par' }], keepFromRevision: 4 });
  assert.deepEqual([...m.overlays.keys()], [6]);
  assert.deepEqual(m.overlays.get(6)!.fragments[0].baselines, [300 * U]);
  m.applyLayout({ pages: [], pagesTotal: 1, placements: [], keepFromRevision: null });
  assert.equal(m.overlays.size, 0);
  assert.equal(m.pages.size, 1);
});

test('reanchor extends rows past the placement on its last page', () => {
  const rows = [line(0, 10), line(0, 22), line(0, 34)];
  const f = reanchor([frag(3, [50, 50], [200, 212])], rows, new Map());
  assert.equal(f.length, 1);
  assert.deepEqual(f[0].baselines, [200 * U, 212 * U, 224 * U]);
  assert.equal(f[0].approximate, true);
});

test('a stale layout preserves captured spacing for retained live rows with matching boxes', () => {
  const m = new PreviewModel();
  const layout = (y: number) => ({
    pages: [page(1, [line(10, y), line(10, y + 30)])], pagesTotal: 1,
    placements: [{ par_id: 5, fragments: [frag(1, [10, 10], [y, y + 30])], lines: 2, kind: 'par' }],
    keepFromRevision: 2,
  });
  m.applyLayout(layout(100));
  m.applyParagraph(5, dl([line(0, 7), line(0, 19)], 'paragraph'), [frag(1, [10, 10], [100, 130])], 3);
  m.applyLayout(layout(200));
  assert.deepEqual(m.overlays.get(5)!.fragments[0].baselines, [200 * U, 230 * U]);
});

test('stale layouts retain page spacing when edited glyph heights and descenders still fit', () => {
  const m = new PreviewModel();
  const layout = (y: number) => ({
    pages: [page(1, [line(10, y), line(10, y + 30), line(10, y + 60)])], pagesTotal: 1,
    placements: [{ par_id: 5, fragments: [frag(1, [10, 10, 10], [y, y + 30, y + 60])], lines: 3, kind: 'par' }],
    keepFromRevision: 2,
  });
  m.applyLayout(layout(100));
  const rows = [line(0, 7), line(5, 19, { h: 8 * U, d: 3 * U }), line(0, 31)];
  m.applyParagraph(5, dl(rows, 'paragraph'), [frag(1, [10, 15, 10], [100, 130, 160])], 3);
  m.applyLayout(layout(200));
  assert.deepEqual(m.overlays.get(5)!.fragments[0].baselines, [200 * U, 230 * U, 260 * U]);
  assert.deepEqual(m.overlays.get(5)!.fragments[0].xs, [10 * U, 15 * U, 10 * U]);
});

test('combined row growth cannot overlap even when each change fits on its own', () => {
  const pages = new Map([[1, page(1, [line(10, 200), line(10, 220)])]]);
  const placed = [frag(1, [10, 10], [200, 220])];
  const rows = [line(0, 7, { d: 11 * U }), line(0, 30, { h: 10 * U })];
  assert.deepEqual(reanchor(placed, rows, pages)[0].baselines, [200 * U, 223 * U]);
});

test('reanchoring verifies every row across pages and retains current horizontal offsets', () => {
  const pages = new Map([[1, page(1, [line(10, 200), line(10, 240)])], [2, page(2, [line(20, 70)])]]);
  const placed = [frag(1, [10, 10], [200, 240]), frag(2, [20], [70], 3)];
  const rows = [line(0, 7), line(5, 19), line(0, 31)];
  const result = reanchor(placed, rows, pages);
  assert.deepEqual(result.map(f => f.baselines), [[200 * U, 240 * U], [70 * U]]);
  assert.deepEqual(result[0].xs, [10 * U, 15 * U]);
  for (const change of ['height', 'depth', 'count', 'missing page', 'missing row', 'ambiguous row']) {
    const changed = structuredClone(pages);
    const live = structuredClone(rows);
    if (change === 'height') live[1].h = 40 * U;
    if (change === 'depth') live[0].d = 35 * U;
    if (change === 'count') live.push(line(0, 43));
    if (change === 'missing page') changed.delete(2);
    if (change === 'missing row') changed.get(2)!.dl.lines = [];
    if (change === 'ambiguous row') changed.get(2)!.dl.lines.push(line(20, 70));
    assert.deepEqual(reanchor(placed, live, changed)[0].baselines, [200 * U, 212 * U], change);
  }
});

test('a removed span hides its rows and draws nothing', () => {
  const m = setup();
  const empty = dl([], '');
  m.applyParagraph(5, empty, [], 4);
  assert.deepEqual([...m.hiddenLines(1)].sort(), [1, 2]);
  assert.deepEqual([...m.hiddenLines(2)], [0]);
  assert.equal(m.overlaysOn(1).length, 0);
});

test('cached pictures in a live unit move with their row, taken only from the unit\'s own lines', () => {
  assert.deepEqual(cachedPicture(['u', 'cached_picture', '3 100 200 300 400']), { index: 3, x: 100, y: 200, w: 300, h: 400 });
  assert.equal(cachedPicture(['u', 'pdf_literal', 'x']), undefined);
  assert.equal(cachedPicture(['g', 1, 65, 3, 0, 0, 0, 0]), undefined);
  // page: two pictures of the SAME size; line 0 belongs to the live unit, line 1 to another one
  const page = dl([
    line(10, 80, { unit: 4, items: [['u', 'cached_picture', `7 ${10 * U} ${50 * U} ${80 * U} ${30 * U}`]] }),
    line(10, 300, { unit: 9, items: [['u', 'cached_picture', `2 ${10 * U} ${270 * U} ${80 * U} ${30 * U}`]] }),
  ]);
  // live unit: its picture (with a different index, as a separate LuaTeX run gives it), row moved 12 pt down
  const unitLine = line(0, 30, { items: [['u', 'cached_picture', `1 0 0 ${80 * U} ${30 * U}`]] });
  const rows = [{ line: unitLine, dx: 10 * U, dy: 62 * U }];
  const moves = cachedPictureMoves(page, rows, new Set([0]));
  assert.deepEqual(moves, [{ src: { x: 10 * U, y: 50 * U, w: 80 * U, h: 30 * U }, dst: { x: 10 * U, y: 62 * U, w: 80 * U, h: 30 * U } }]);
  // the other unit's picture is never a candidate
  assert.deepEqual(cachedPictureMoves(page, rows, new Set([])), []);
  // two pictures of the same size in one unit pair one to one
  const two = [rows[0], { line: unitLine, dx: 10 * U, dy: 300 * U }];
  assert.equal(cachedPictureMoves(page, two, new Set([0])).length, 1);
});

test('a unit owns every page line of its capture unit, not only the lines at its placement rows', () => {
  const m = new PreviewModel();
  // unit 5: a text row at 100 pt (placed) and a picture row at 140 pt the placement does not pin
  // down; another unit's row at 200 pt
  m.applyLayout({
    pages: [page(1, [line(10, 100, { unit: 3 }), line(40, 140, { unit: 3 }), line(10, 200, { unit: 8 })])],
    pagesTotal: 1,
    placements: [
      { par_id: 5, fragments: [frag(1, [10], [100])], lines: 2, kind: 'par' },
      { par_id: 6, fragments: [frag(1, [10], [200])], lines: 1, kind: 'par' },
    ],
    keepFromRevision: null,
  });
  assert.deepEqual([...m.ownLines(1, 5)].sort(), [0, 1]);
  assert.deepEqual([...m.ownLines(1, 6)], [2]);
  m.applyParagraph(5, dl([line(0, 7)], 'paragraph'), [frag(1, [10], [100])], 2);
  assert.deepEqual([...m.hiddenLines(1)].sort(), [0, 1]);
});

test('dropping a shortened overlay redraws every background page it hid', () => {
  const m = setup();
  m.applyParagraph(5, dl([line(0, 7)], 'paragraph'), [frag(1, [10], [112])], 3);
  assert.deepEqual([...m.hiddenLines(2)], [0]);
  const dirty = m.applyLayout({
    pages: [], pagesTotal: 2,
    placements: [{ par_id: 5, fragments: [frag(1, [10, 10], [112, 124]), frag(2, [10], [100])], lines: 3, kind: 'par' }],
    keepFromRevision: null,
  });
  assert.deepEqual([...dirty].sort(), [1, 2]);
  assert.equal(m.hiddenLines(2).size, 0);
});

test('dropping an empty deletion overlay redraws its hidden background pages', () => {
  const m = setup();
  m.applyParagraph(5, dl([], 'paragraph'), [], 3);
  assert.deepEqual([...m.hiddenLines(2)], [0]);
  const dirty = m.applyLayout({ pages: [], pagesTotal: 2, placements: [], keepFromRevision: 3, dropOverlayIds: [5] });
  assert.deepEqual([...dirty].sort(), [1, 2]);
  assert.equal(m.hiddenLines(2).size, 0);
});

test('reanchoring an empty overlay redraws both its old and new hidden backgrounds', () => {
  const m = setup();
  m.applyParagraph(6, dl([], 'paragraph'), [], 3);
  assert.deepEqual([...m.hiddenLines(1)], [0]);
  const dirty = m.applyLayout({
    pages: [], pagesTotal: 2,
    placements: [{ par_id: 6, fragments: [frag(2, [10], [100])], lines: 1, kind: 'heading:section' }],
    keepFromRevision: 3,
  });
  assert.deepEqual([...dirty].sort(), [1, 2]);
  assert.equal(m.hiddenLines(1).size, 0);
  assert.deepEqual([...m.hiddenLines(2)], [0]);
});

test('an overlapping captured pair cannot trade depth for height across a third row', () => {
  const pages = new Map([[1, page(1, [line(10, 100), line(10, 120, { d: 30 * U }), line(10, 130)])]]);
  const placed = [frag(1, [10, 10, 10], [100, 120, 130])];
  const rows = [line(0, 7), line(0, 19), line(0, 57, { h: 35 * U })];
  assert.deepEqual(reanchor(placed, rows, pages)[0].baselines, [100 * U, 112 * U, 150 * U]);
});

test('a distant tall row also limits growth beyond the immediately preceding row', () => {
  const pages = new Map([[1, page(1, [line(10, 100, { d: 30 * U }), line(10, 120), line(10, 140)])]]);
  const placed = [frag(1, [10, 10, 10], [100, 120, 140])];
  const rows = [line(0, 7, { d: 30 * U }), line(0, 50), line(0, 70, { h: 12 * U })];
  assert.deepEqual(reanchor(placed, rows, pages)[0].baselines, [100 * U, 143 * U, 163 * U]);
});
