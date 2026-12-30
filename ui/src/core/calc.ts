/** Evaluates `+ - * / ( )` on numbers, as typed into a number field. `NaN` if it is not one. */
export function calculate(text: string): number {
  const t = text.replace(/,(?=\d)/g, '.').replace(/[%°\s]|px|dB|x$/g, '');
  let i = 0;
  const sum = (): number => {
    let v = product();
    while (t[i] === '+' || t[i] === '-') v = t[i++] === '+' ? v + product() : v - product();
    return v;
  };
  const product = (): number => {
    let v = unary();
    while (t[i] === '*' || t[i] === '/') v = t[i++] === '*' ? v * unary() : v / unary();
    return v;
  };
  const unary = (): number => {
    if (t[i] === '-') return (i++, -unary());
    if (t[i] === '+') return (i++, unary());
    if (t[i] === '(') {
      i++;
      const v = sum();
      if (t[i++] !== ')') return NaN;
      return v;
    }
    const m = /^(\d+\.?\d*|\.\d+)/.exec(t.slice(i));
    if (!m) return NaN;
    i += m[0].length;
    return Number(m[0]);
  };
  const v = t ? sum() : NaN;
  return i === t.length && Number.isFinite(v) ? v : NaN;
}
