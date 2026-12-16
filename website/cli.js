// Keep both sets of links usable even when the visitor disables JavaScript.
export function initCli() {
  const toggle = document.getElementById('cli-toggle');
  const panel = document.getElementById('cli-panel');
  if (!panel.showModal) return () => {};

  // Keep a single copy of the release links, including without JavaScript.
  const fallback = document.getElementById('cli-fallback');
  panel.querySelector('.cli-body').append(fallback.querySelector('.cli-commands'));
  fallback.remove();
  const copy = document.getElementById('cli-copy');
  const notice = document.getElementById('cli-notice');
  const systems = [...panel.querySelectorAll('[data-cli-system]')];
  const platforms = [...panel.querySelectorAll('[data-cli]')].map(row => {
    const command = row.querySelector('code');
    const script = row.querySelector('[data-script]');
    const archive = row.querySelector('[data-package]');
    const alternate = row.querySelector('[data-alternate]');
    return { row, command, script, archive, alternate, text: command.textContent,
      primary: script.href, backup: alternate.href, file: archive.href };
  });
  let current = /Windows/i.test(navigator.userAgent) ? 'windows' : 'linux';
  let github = false;
  let labels;
  let timer;
  let generation = 0;

  function render() {
    generation++;
    clearTimeout(timer);
    notice.textContent = '';
    for (const button of systems) {
      button.setAttribute('aria-pressed', String(button.dataset.cliSystem === current));
    }
    for (const item of platforms) {
      item.row.hidden = item.row.dataset.cli !== current;
      item.script.href = github ? item.backup : item.primary;
      item.command.textContent = item.text.replace(item.primary, item.script.href);
      item.archive.href = github ? item.file.replace('https://memo.djhx.site/downloads/releases/',
        'https://github.com/Koril33/djhx-memo/releases/download/') : item.file;
      item.alternate.textContent = labels[github ? 'cli.primary' : 'cli.backup'];
    }
  }

  toggle.hidden = false;
  toggle.addEventListener('click', () => {
    // WebKit doesn't focus a clicked button. Give the dialog a consistent
    // return target and close the platform menu before entering the top layer.
    toggle.focus({ preventScroll: true });
    const root = document.documentElement;
    root.style.setProperty('--cli-gutter', (window.innerWidth - root.clientWidth) + 'px');
    for (const button of systems) button.autofocus = button.dataset.cliSystem === current;
    render();
    panel.showModal();
    panel.scrollTop = 0;
  });
  panel.addEventListener('close', () => {
    if (panel.open) return;
    document.documentElement.style.removeProperty('--cli-gutter');
    render();
  });
  document.getElementById('cli-close').addEventListener('click', () => panel.close());
  // A selection dragged from the command onto the backdrop isn't a dismissal.
  let pressedOutside = false;
  panel.addEventListener('pointerdown', event => { pressedOutside = event.target === panel; });
  panel.addEventListener('click', event => {
    if (pressedOutside && event.target === panel) panel.close();
    pressedOutside = false;
  });
  for (const button of systems) {
    button.addEventListener('click', () => {
      current = button.dataset.cliSystem;
      render();
    });
  }
  for (const item of platforms) {
    // The fallback link becomes a local source switch after enhancement.
    const button = document.createElement('button');
    button.type = 'button';
    button.dataset.alternate = '';
    button.addEventListener('click', () => { github = !github; render(); });
    item.alternate.replaceWith(button);
    item.alternate = button;
  }
  copy.addEventListener('click', async () => {
    const id = ++generation;
    clearTimeout(timer);
    const code = platforms.find(p => !p.row.hidden).command;
    let message;
    try {
      await navigator.clipboard.writeText(code.textContent);
      message = 'cli.copied';
    } catch {
      if (id !== generation || !panel.open) return;
      const range = document.createRange();
      range.selectNodeContents(code);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      message = 'cli.selected';
    }
    if (id !== generation || !panel.open) return;
    notice.textContent = labels[message];
    // Long commands can put the status below the fold in landscape.
    notice.scrollIntoView({ block: 'nearest' });
    timer = setTimeout(() => { notice.textContent = ''; }, 2500);
  });
  return dict => { labels = dict; render(); };
}
