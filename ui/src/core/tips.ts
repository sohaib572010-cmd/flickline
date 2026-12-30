// A button that shows only an icon says what it does when the pointer rests on it.
export function installTips(): () => void {
  const on = (e: Event): void => {
    const b = (e.target as Element | null)?.closest?.('button');
    if (!b || b.title || b.textContent.trim()) return;
    const name = b.getAttribute('aria-label');
    if (name) b.title = name;
  };
  document.addEventListener('pointerover', on, true);
  document.addEventListener('focusin', on, true);
  return () => {
    document.removeEventListener('pointerover', on, true);
    document.removeEventListener('focusin', on, true);
  };
}
