/// <reference lib="dom" />
/// <reference path="../webview/opentype.d.ts" />
import assert from 'node:assert/strict';
import { promises as fs } from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import { realEngineFixture, realEngineUnavailable, glyphText } from './realEngineFixture';
import { twoPagePdf } from './pdfFixture';
import { PreviewModel } from '../webview/model';
import type { DisplayList } from '../src/protocol';
import { FontStore, IDENTITY, ImageStore, Painter } from '../webview/render';

function assertMarkerColor(dl: DisplayList, marker: string, expected: string): void {
  const ink: { text: string; color: string }[] = [];
  const context = {
    fillStyle: '', setTransform() {}, fillRect() {},
    fillText(this: { fillStyle: string }, text: string) { ink.push({ text, color: this.fillStyle }); },
  } as unknown as CanvasRenderingContext2D;
  const painter = new Painter(context, IDENTITY,
    { get: () => undefined } as unknown as FontStore,
    { get: () => undefined } as unknown as ImageStore, { nativeText: true });
  painter.draw(dl, dl.other);
  for (const row of dl.lines) painter.draw(dl, row.items);
  const at = ink.map(glyph => glyph.text).join('').indexOf(marker);
  assert.ok(at >= 0, `missing color marker ${marker}`);
  for (const glyph of ink.slice(at, at + marker.length)) assert.equal(glyph.color, expected, `${marker}: ${glyph.text}`);
}

for (const variant of [
  { documentClass: 'amsart', environment: 'figure', placement: 'tbp', packages: '' },
  { documentClass: 'article', environment: 'table', placement: 'tbp', packages: ',float' },
  { documentClass: 'article', environment: 'figure', placement: 'H', packages: ',float' },
  { documentClass: 'IEEEtran', environment: 'table*', placement: 't', packages: '' },
]) {
  test(`proof text stays live around a nested PDF float with captured placement: ${variant.documentClass} ${variant.environment} [${variant.placement}]`, {
    skip: realEngineUnavailable, timeout: 90000,
  }, async () => {
    const f = await realEngineFixture({ source: String.raw`\documentclass{${variant.documentClass}}
  \usepackage{amsthm,graphicx,hyperref,xcolor${variant.packages}}
  \newcommand{\floatheading}{\section*{Float heading}}
  \setlength{\textheight}{240pt}
  \begin{document}
  \begin{proof}
  \color{red}
  Openingmarker follows from the preceding estimate.

  \begin{${variant.environment}}[${variant.placement}]
  \centering
  \includegraphics[width=100pt]{two-pages.pdf}
  \color{blue}
  ${variant.environment === 'table' ? String.raw`\floatheading` : ''}
  \caption{Nestedcaption}\label{fig:nested}
  \end{${variant.environment}}

  Aftermarker follows from the same argument. We use $x+y=z$.
  \begin{equation}x=y+z\label{eq:nested}\end{equation}
  Concludingmarker finishes the proof.
  \end{proof}

  Followingmarker refers to Figure~\ref{fig:nested} and equation~\ref{eq:nested}.
  \end{document}
  ` });
    const model = new PreviewModel();
    f.engine.on('event', event => {
      if (event.event === 'LayoutUpdate') model.applyLayout({ pages: event.pages_changed, pagesTotal: event.pages_total,
        placements: event.placements, keepFromRevision: null });
      if (event.event === 'ParagraphUpdate' && event.status !== 'error') model.applyParagraph(event.par_id, event.dl,
        event.fragments, event.versions.source_revision);
    });
    try {
      await fs.writeFile(path.join(f.temporary, 'project', 'two-pages.pdf'), twoPagePdf());
      await f.start();
      for (const marker of ['Aftermarker', 'Openingmarker', 'Concludingmarker']) {
        const after = f.events.length;
        const at = f.source.indexOf(marker) + marker.length;
        const edit = await f.edit(at, at, 'X');
        assert.equal(edit.routed, 'fast');
        const update = await f.waitFor(after, event => (event.event === 'ParagraphUpdate' || event.event === 'BackgroundScheduled') &&
          event.edit_id === edit.edit_id, 'live proof edit');
        assert.equal(update.event, 'ParagraphUpdate', JSON.stringify(update));
        if (update.event !== 'ParagraphUpdate') throw new Error('Missing live proof');
        assert.equal(update.status, 'ok_degraded', JSON.stringify(update.diagnostics));
        assert.ok(glyphText(update.dl).includes(marker + 'X'));
        assertMarkerColor(update.dl, marker + 'X', 'rgb(255,0,0)');
        assert.ok(update.dl.inserts! > 0, 'page-placed float changes must still receive a full correction');
        assert.deepEqual(update.fragments, model.placements.get(update.par_id), 'body edits must keep captured baselines around the float');
        assert.ok(!glyphText(update.dl).includes('Nestedcaption'), 'the live body must leave the captured float visible');
        let images = 0;
        for (const [page, p] of model.pages) {
          const hidden = model.hiddenLines(page);
          p.dl.lines.forEach((line, index) => {
            if (line.items.some(item => item[0] === 'i')) {
              images++;
              assert.ok(!hidden.has(index), 'the proof overlay must not erase the nested figure');
            }
          });
        }
        assert.equal(images, 1);
        const full = await f.waitFor(after, event => event.event === 'LayoutUpdate' &&
          event.versions.source_revision >= update.versions.source_revision && event.compile.state === 'Ok' &&
          event.convergence.state === 'Converged', 'nested float correction');
        assert.equal(full.event, 'LayoutUpdate');
      }
      const after = f.events.length;
      const at = f.source.indexOf('Nestedcaption') + 'Nestedcaption'.length;
      const edit = await f.edit(at, at, 'X');
      await f.waitFor(after, event => event.event === 'LayoutUpdate' && event.versions.source_revision >= edit.source_revision &&
        event.compile.state === 'Ok' && event.convergence.state === 'Converged', 'updated nested caption');
      const caption = [...model.pages.values()].find(page => glyphText(page.dl).includes('NestedcaptionX'));
      assert.ok(caption, 'the full correction must update the nested caption');
      assertMarkerColor(caption.dl, 'NestedcaptionX', 'rgb(0,0,255)');
      const following = await f.editMarker('Followingmarker');
      assertMarkerColor(following.dl, 'FollowingmarkerX', 'rgb(0,0,0)');
    } finally { await f.close(); }
  });
}
