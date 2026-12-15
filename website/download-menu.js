function detectSystem({ userAgent, maxTouchPoints }) {
  if (/Android/i.test(userAgent)) return 'android';
  // iPadOS can identify itself as a Mac when Safari requests a desktop site.
  if (/iPhone|iPad|iPod/i.test(userAgent) || (/Macintosh/i.test(userAgent) && maxTouchPoints > 1)) return 'ios';
  if (/Windows/i.test(userAgent)) return 'windows';
  if (/Mac/i.test(userAgent)) return 'macos';
  if (/Linux|X11/i.test(userAgent)) return 'linux';
  return '';
}

export function initDownloads() {
  const container = document.getElementById('downloads');
  const actions = container.closest('.download-actions');
  const split = document.getElementById('download-split');
  const primary = document.getElementById('primary-download');
  const choose = document.getElementById('choose-platform');
  const toggle = document.getElementById('platform-toggle');
  const menu = document.getElementById('download-menu');
  const caption = document.getElementById('download-caption');
  const unsupported = document.getElementById('unsupported');
  const items = [...menu.querySelectorAll('a')];
  const triggers = [choose, toggle];
  const system = detectSystem(navigator);
  const current = items.find(item => item.dataset.platform === system);
  let openedBy;

  menu.setAttribute('role', 'menu');
  for (const item of items) {
    item.setAttribute('role', 'menuitem');
    item.tabIndex = -1;
    item.addEventListener('click', () => closeMenu(true));
  }

  if (current) {
    primary.href = current.href;
    primary.hidden = false;
    current.querySelector('.current-system').hidden = false;
    caption.textContent = current.querySelector('.platform-spec').textContent + ', v' + current.dataset.version;
    caption.hidden = false;
  } else {
    choose.hidden = false;
    unsupported.classList.toggle('emphasized', system === 'macos' || system === 'ios');
  }

  menu.hidden = true;
  container.dataset.enhanced = '';
  split.hidden = false;

  function fitMenu() {
    if (menu.hidden) return;
    // On narrow screens the CLI button occupies a second row. Keep it
    // reachable on either side of the menu, including after scrolling.
    const bounds = actions.getBoundingClientRect();
    const below = Math.max(0, document.documentElement.clientHeight - bounds.bottom - 20);
    const above = Math.max(0, bounds.top - 20);
    const stacked = bounds.height > split.offsetHeight + 1;
    const placeAbove = (stacked && above >= 160) || (menu.scrollHeight + 2 > below && above > below);
    container.dataset.placement = placeAbove ? 'above' : 'below';
    menu.style.setProperty('--menu-space', (placeAbove ? above : below) + 'px');
  }

  function openMenu(trigger, index = 0) {
    openedBy = trigger;
    menu.hidden = false;
    for (const button of triggers) button.setAttribute('aria-expanded', 'true');
    fitMenu();
    items[index].focus({ preventScroll: true });
    items[index].scrollIntoView({ block: 'nearest' });
  }

  function closeMenu(restoreFocus = false) {
    if (menu.hidden) return;
    menu.hidden = true;
    for (const button of triggers) button.setAttribute('aria-expanded', 'false');
    if (restoreFocus) openedBy.focus({ preventScroll: true });
  }

  for (const button of triggers) {
    button.addEventListener('click', () => {
      if (menu.hidden) openMenu(button);
      else closeMenu(true);
    });
    button.addEventListener('keydown', event => {
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
      event.preventDefault();
      openMenu(button, event.key === 'ArrowUp' ? items.length - 1 : 0);
    });
  }

  menu.addEventListener('keydown', event => {
    if (event.key === 'Tab') {
      closeMenu(true);
      return;
    }
    const index = items.indexOf(document.activeElement);
    let next;
    switch (event.key) {
      case 'ArrowDown': next = (index + 1) % items.length; break;
      case 'ArrowUp': next = (index - 1 + items.length) % items.length; break;
      case 'Home': next = 0; break;
      case 'End': next = items.length - 1; break;
      default: return;
    }
    event.preventDefault();
    items[next].focus();
  });

  container.addEventListener('focusout', event => {
    if (event.relatedTarget && !container.contains(event.relatedTarget)) closeMenu();
  });
  document.addEventListener('click', event => {
    if (!menu.contains(event.target) && !triggers.some(button => button.contains(event.target))) closeMenu();
  });
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape' && !menu.hidden) {
      event.preventDefault();
      closeMenu(true);
    }
  });
  window.addEventListener('resize', fitMenu);

  return format => {
    if (current) primary.querySelector('span').textContent = format.replace('{os}', current.querySelector('strong').textContent);
    fitMenu();
  };
}
