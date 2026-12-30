/**
 * How well a query fits a title: 0 = not at all. Whole words and their
 * beginnings count most, then parts of words, then letters in order.
 * `extra` holds further words, which count less.
 */
export function score(query: string, title: string, extra = ''): number {
  const q = query.toLowerCase().trim();
  const t = title.toLowerCase();
  if (!q) return 1;
  if (t === q) return 1000;
  let sum = 0;
  for (const w of q.split(/\s+/)) {
    const i = t.indexOf(w);
    if (i === 0) sum += 120;
    else if (i > 0) sum += /[\s-]/.test(t[i - 1] ?? '') ? 100 : 60;
    else if (extra.toLowerCase().includes(w)) sum += 30;
    else if (w.length > 1 && inOrder(w, t)) sum += 12;
    else return 0;
  }
  if (t.startsWith(q)) sum += 60;
  return sum - Math.min(20, t.length / 6);
}

function inOrder(letters: string, text: string): boolean {
  let at = -1;
  for (const c of letters) {
    at = text.indexOf(c, at + 1);
    if (at < 0) return false;
  }
  return true;
}
