// The engine mirrors the project root. Send only literal sibling chapters as
// virtual files, without ever widening that root to a user's home directory.
import { existsSync, lstatSync, realpathSync } from 'fs';
import * as path from 'path';

const literal = /%[^\n]*|\\\\|\\(?:verb\*?|lstinline|mintinline)\b[^\n]*|\\begin\{(verbatim\*?|Verbatim|lstlisting|listing|minted|comment)\}[\s\S]*?(?:\\end\{\1\}|$)|\\(?:input|include\*?|subfile)[ \t]*\{\.\.\/([^{}\\%#$~:\r\n]+)\}/g;

/** Do not follow a symlink at any level, including after a file replacement. */
export function regularChapter(parent: string, file: string, allowMissing = false): string | undefined {
  let current = parent;
  try {
    for (const part of path.relative(parent, file).split(path.sep)) {
      if (!part || part.startsWith('.')) return;
      current = path.join(current, part);
      const st = lstatSync(current, { throwIfNoEntry: false });
      if (!st) return allowMissing && current === file ? file : undefined;
      if (current === file ? !st.isFile() : !st.isDirectory()) return;
    }
    // On APFS, TeX can spell the same chapter differently from its editor.
    // Keep the workspace prefix (e.g. /var rather than /private/var).
    const rel = path.relative(realpathSync.native(parent), realpathSync.native(file));
    if (rel && !rel.startsWith('.') && !path.isAbsolute(rel)) return path.join(parent, rel);
  } catch { return; }
}

export function mapParentInputs(root: string, text: string, aliases: Map<string, string>,
  excluded: (file: string) => boolean): string {
  if (!text.includes('../')) return text;
  const parent = path.dirname(root);
  if (parent === path.parse(root).root) return text;
  return text.replace(literal, (command, _env: string, target: string) => {
    if (!target) return command;
    const rel = path.extname(target) ? target : target + '.tex';
    if (!/\.tex$/i.test(rel) || rel.split('/').some(part => !part || part.startsWith('.'))) return command;
    const file = regularChapter(parent, path.join(parent, rel), true);
    if (!file || file.startsWith(root + path.sep) || excluded(file)) return command;
    let alias = aliases.get(file);
    if (!alias) {
      // Two ASCII bytes replace ".." without moving columns or UTF-8 edit offsets.
      const dir = [...'0123456789abcdefghijklmnopqrstuvwxyz'].map(i => 'p' + i)
        .find(name => !existsSync(path.join(root, name)));
      if (!dir) return command;
      alias = dir + '/' + rel;
      aliases.set(file, alias);
    }
    return command.replace('../', alias.slice(0, 2) + '/');
  });
}

export function touchesParentInput(before: string, after: string,
  changes: readonly {rangeOffset: number; rangeLength: number; text: string}[]): boolean {
  const line = (s: string, i: number, n: number) => {
    const end = s.indexOf('\n', i + n);
    const row = s.slice(s.lastIndexOf('\n', i - 1) + 1, end < 0 ? s.length : end);
    return row.includes('../') || (/\\(?:begin|end)\{(?:verbatim|Verbatim|lstlisting|listing|minted|comment)/.test(row)
      && s.includes('../'));
  };
  // VS Code sends simultaneous cursors right-to-left. Walk left-to-right
  // to account for the shift of each changed line in the final text.
  let shift = 0, end = 0;
  for (let k = changes.length - 1; k >= 0; k--) {
    const {rangeOffset: i, rangeLength, text} = changes[k];
    if (i < end) return before.includes('../') || after.includes('../');
    if (line(before, i, rangeLength) || line(after, i + shift, text.length)) return true;
    shift += text.length - rangeLength;
    end = i + rangeLength;
  }
  return false;
}
