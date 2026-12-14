const root = document.documentElement;
const en = root.lang === 'en';
const mode = document.querySelector('#theme');
const copy = document.querySelector('#copy');
function theme(value) {
  root.dataset.theme =
    value === 'auto'
      ? matchMedia('(prefers-color-scheme: dark)').matches
        ? 'dark'
        : 'light'
      : value;
  mode.title =
    root.dataset.theme === 'dark'
      ? en
        ? 'Switch to light'
        : '切换至浅色'
      : en
        ? 'Switch to dark'
        : '切换至深色';
  mode.setAttribute('aria-label', mode.title);
}
let initial = root.dataset.theme;
try {
  initial = localStorage.getItem('memo-site-theme') || initial;
} catch {}
theme(initial);
mode.hidden = copy.hidden = false;
mode.onclick = () => {
  theme(root.dataset.theme === 'dark' ? 'light' : 'dark');
  try {
    localStorage.setItem('memo-site-theme', root.dataset.theme);
  } catch {}
};
let reset;
copy.onclick = async () => {
  copy.disabled = true;
  const field = document.querySelector('#origin');
  const label = copy.querySelector('span');
  try {
    await navigator.clipboard.writeText(field.textContent);
    label.textContent = en ? 'Copied' : '已复制';
  } catch {
    const range = document.createRange();
    range.selectNodeContents(field);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    label.textContent = en ? 'Copy selection' : '请手动复制';
  }
  copy.disabled = false;
  clearTimeout(reset);
  reset = setTimeout(() => {
    label.textContent = en ? 'Copy' : '复制';
  }, 2400);
};
