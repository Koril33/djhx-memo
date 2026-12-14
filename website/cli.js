// Keep both sets of links usable even when the visitor disables JavaScript.
export function initCli() {
  const toggle = document.getElementById('cli-toggle');
  const panel = document.getElementById('cli-panel');
  const copy = document.getElementById('cli-copy');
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
    copy.querySelector('span').textContent = labels['cli.copy'];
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

  function expand(open) {
    toggle.setAttribute('aria-expanded', String(open));
    panel.hidden = !open;
    render();
  }

  toggle.hidden = false;
  panel.hidden = true;
  panel.querySelector('.cli-tools').hidden = false;
  toggle.addEventListener('click', () => expand(panel.hidden));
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
      if (id !== generation) return;
      const range = document.createRange();
      range.selectNodeContents(code);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      message = 'cli.selected';
    }
    if (id !== generation) return;
    const status = copy.querySelector('span');
    status.textContent = labels[message];
    timer = setTimeout(() => { status.textContent = labels['cli.copy']; }, 2500);
  });
  document.addEventListener('keydown', event => {
    if (event.defaultPrevented || event.key !== 'Escape' || panel.hidden) return;
    // WebKit leaves focus on the document when clicking a button with a mouse.
    if (!event.target.closest('textarea, [contenteditable], input:not([type=radio])')) {
      expand(false);
      toggle.focus();
    }
  });
  return dict => { labels = dict; render(); };
}
