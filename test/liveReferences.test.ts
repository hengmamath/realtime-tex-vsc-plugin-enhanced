import assert from 'node:assert/strict';
import { test } from 'node:test';
import { glyphText, realEngineFixture, realEngineUnavailable } from './realEngineFixture';

test('moving a label between align rows refreshes the number and link without a manual compile', {
  skip: realEngineUnavailable, timeout: 90000,
}, async () => {
  const before = String.raw`a&=10\\
  b&=11\label{eq:two}`;
  const f = await realEngineFixture({ source: String.raw`\documentclass{article}
\usepackage{amsmath,hyperref}
\begin{document}
First formula.
\begin{align}
  ${before}
\end{align}

BODY See \eqref{eq:two}.
\end{document}
` });
  try {
    const first = await f.start();
    assert.ok(glyphText(first.pages_changed[0].dl).includes('BODYSee(2).'));
    const at = f.source.indexOf(before), after = f.events.length;
    const edit = await f.edit(at, at + before.length, String.raw`a&=10\label{eq:two}\\
  b&=11`);
    await f.waitFor(after, e => e.event === 'LayoutUpdate' && e.versions.source_revision >= edit.source_revision &&
      e.convergence.state === 'Converged' && e.compile.state === 'Ok', 'automatic renumbering');
    const {dl} = await f.editMarker('BODY');
    assert.equal(glyphText(dl), 'BODYXSee(1).');
    const links = [...dl.other, ...dl.lines.flatMap(line => line.items)].filter(item => item[0] === 'L');
    assert.ok(links.some(item => item[1] === 'name:equation.1'));
    assert.ok(!links.some(item => item[1] === 'name:equation.2'));
  } finally { await f.close(); }
});

for (const { name, preamble, body, key, replacement, present, missing } of [
  {
    name: 'removing the last label clears ref and pageref without touching preamble definitions',
    preamble: String.raw`\makeatletter
\def\r@local{{7}{8}{}{}{}}
\def\rtex@undefined@aux@marker{defined}
\makeatother`,
    body: String.raw`\section{Alpha}\label{old}

BODYA See \ref{old} on page \pageref{old} and \ref{local}.`,
    key: '\\label{old}', replacement: '',
    present: 'See1onpage1and7.', missing: 'See??onpage??and7.',
  },
  {
    name: 'renaming an equation label clears eqref and renumbers the remaining showonlyrefs tag',
    preamble: String.raw`\usepackage{mathtools}
\mathtoolsset{showonlyrefs}
\usepackage{hyperref}`,
    body: String.raw`Alpha.
\begin{equation}\label{old} a=1 \end{equation}

Another.
\begin{equation}\label{kept} b=2 \end{equation}

BODYA See \eqref{old} and \eqref{kept}.`,
    key: '\\label{old}', replacement: '\\label{new}',
    present: 'See(1)and(2).', missing: 'See(??)and(1).',
  },
  {
    name: 'renaming a bibliography key clears only its cite',
    preamble: '',
    body: String.raw`BODYA See \cite{old} and \cite{kept}.

\begin{thebibliography}{9}
\bibitem{old} Old text.
\bibitem{kept} Kept text.
\end{thebibliography}`,
    key: '\\bibitem{old}', replacement: '\\bibitem{new}',
    present: 'See[1]and[2].', missing: 'See[?]and[2].',
  },
]) {
  test(name, { skip: realEngineUnavailable, timeout: 90000 }, async () => {
    const f = await realEngineFixture({ source: String.raw`\documentclass{article}
${preamble}
\begin{document}
${body}
\end{document}
` });
    try {
      await f.start();
      const at = f.source.indexOf(key);
      assert.ok(at >= 0);
      const editBody = (text: string) => {
        const pos = f.source.indexOf('BODY') + 4;
        return f.editLive(pos, pos + 1, text, 'reference paragraph');
      };
      const first = await editBody('X');
      assert.equal(glyphText(first.dl), 'BODYX' + present);
      const removed = await f.edit(at, at + key.length, replacement);
      await f.layout(removed.source_revision);
      const second = await editBody('Y');
      assert.equal(glyphText(second.dl), 'BODYY' + missing);
      const restored = await f.edit(at, at + replacement.length, key);
      await f.layout(restored.source_revision);
      const third = await editBody('Z');
      assert.equal(glyphText(third.dl), 'BODYZ' + present);
      assert.equal(third.versions.engine_generation, first.versions.engine_generation);
    } finally { await f.close(); }
  });
}
