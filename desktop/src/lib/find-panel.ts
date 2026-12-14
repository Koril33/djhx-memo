import { isolateHistory } from '@codemirror/commands';
import { EditorState, Transaction } from '@codemirror/state';
import {
  closeSearchPanel,
  findNext,
  findPrevious,
  getSearchQuery,
  openSearchPanel,
  SearchQuery,
  setSearchQuery,
} from '@codemirror/search';
import { EditorView, runScopeHandlers, type Panel, type ViewUpdate } from '@codemirror/view';
import type { Translator } from './i18n';
import './find-panel.css';

type Hit = { from: number; to: number; precise: boolean; match?: RegExpExecArray };
const hits = (state: EditorState, query: SearchQuery) =>
  query.getCursor(state) as unknown as Iterable<Hit>;

// While typing, keep the current hit if the longer query still matches there.
// CodeMirror's findNext deliberately selects the entire active search field.
export function incrementalHit(state: EditorState, query: SearchQuery) {
  if (!query.valid) return;
  const anchor = state.selection.main.from;
  let first: Hit | undefined;
  for (const hit of hits(state, query)) {
    first ??= hit;
    if (hit.from >= anchor) return hit;
  }
  return first;
}

function expanded(text: string, match?: RegExpExecArray) {
  if (!match) return text;
  return text.replace(/\$([$&]|[1-9]\d?)/g, (raw: string, k: string) => {
    if (k === '$') return '$';
    if (k === '&') return match[0];
    return +k < match.length ? (match[+k] ?? '') : raw;
  });
}

/** Plan a single undoable edit on one immutable document. Check the final UTF-8
 * size before dispatch and bound growth even for very frequent matches. */
export function replacement(state: EditorState, query: SearchQuery, text: string, all: boolean) {
  if (state.readOnly || !query.valid) return null;
  const sel = state.selection.main;
  let start = -1,
    end = 0;
  let result = '';
  const max = 1024 * 1024;
  for (const m of hits(state, query)) {
    if (m.precise === false || (!all && (m.from !== sel.from || m.to !== sel.to))) continue;
    if (start < 0) start = m.from;
    else result += state.sliceDoc(end, m.from);
    result += expanded(text, m.match);
    if (result.length > max) return 'limit';
    end = m.to;
    if (!all) break;
  }
  if (start < 0) return null;
  const next = state.sliceDoc(0, start) + result + state.sliceDoc(end);
  if (new TextEncoder().encode(next).length > max) return 'limit';
  return { from: start, to: end, insert: result };
}

function button(label: string, caption: string, click: () => void) {
  const b = document.createElement('button');
  b.type = 'button';
  b.title = label;
  b.setAttribute('aria-label', label);
  b.textContent = caption;
  b.addEventListener('click', click);
  return b;
}
function input(label: string) {
  const el = document.createElement('input');
  el.placeholder = label;
  el.setAttribute('aria-label', label);
  el.spellcheck = false;
  el.autocomplete = 'off';
  return el;
}
function row(name: string) {
  const el = document.createElement('div');
  el.className = name;
  return el;
}

/** Desktop and web share one keyboard and pointer surface. All changes pass
 * through the normal editor update listener and its persistence pipeline. */
export function createFindPanel(view: EditorView, t: Translator): Panel {
  const dom = row('memo-find-panel'),
    first = row('memo-find-row'),
    second = row('memo-find-row memo-replace-row');
  const search = input(t('findPlaceholder')),
    replace = input(t('replacePlaceholder'));
  search.className = 'memo-find-input';
  search.setAttribute('main-field', 'true');
  const count = row('memo-find-count');
  count.setAttribute('role', 'status');
  const message = row('memo-find-message');
  message.setAttribute('role', 'alert');
  const toggle = button(t('toggleReplace'), '›', () => expand(!!second.hidden));
  toggle.className = 'memo-replace-toggle';
  const prev = button(t('findPrev'), '↑', () => findPrevious(view));
  const next = button(t('findNext'), '↓', () => findNext(view));
  const close = button(t('findClose'), '×', () => closeSearchPanel(view));
  close.className = 'memo-find-close';
  const once = button(t('replaceOne'), t('replaceOne'), () => apply(false));
  const every = button(t('replaceEvery'), t('replaceEvery'), () => apply(true));
  let composing = false;
  const option = (label: string, caption: string) => {
    const b = button(label, caption, () => {
      b.setAttribute('aria-pressed', String(!pressed(b)));
      commit();
    });
    return b;
  };
  const pressed = (b: HTMLButtonElement) => b.getAttribute('aria-pressed') === 'true';
  const matchCase = option(t('findCaseSensitive'), 'Aa'),
    word = option(t('findWord'), 'ab'),
    regex = option(t('findRegex'), '.*');
  word.className = 'memo-find-word';
  const box = row('memo-find-box');
  box.append(search, matchCase, word, regex);
  first.append(toggle, box, count, prev, next, close);
  second.append(replace, once, every);
  second.hidden = true;
  dom.append(first, second, message);
  toggle.setAttribute('aria-expanded', 'false');
  function expand(open: boolean) {
    if (view.state.readOnly) open = false;
    second.hidden = !open;
    toggle.setAttribute('aria-expanded', String(open));
    (open && search.value ? replace : search).focus();
  }
  function commit() {
    if (composing) return;
    const q = new SearchQuery({
      search: search.value,
      literal: true,
      caseSensitive: pressed(matchCase),
      wholeWord: pressed(word),
      regexp: pressed(regex),
    });
    if (!q.eq(getSearchQuery(view.state))) {
      const hit = incrementalHit(view.state, q);
      const change = setSearchQuery.of(q);
      if (hit) {
        view.dispatch({
          effects: [change, EditorView.scrollIntoView(hit.from)],
          selection: { anchor: hit.from, head: hit.to },
          userEvent: 'select.search',
        });
      } else view.dispatch({ effects: change });
    }
    draw();
  }
  function apply(all: boolean) {
    if (composing || view.composing || view.state.readOnly) return;
    const q = getSearchQuery(view.state);
    if (!q.valid || q.search !== search.value) return;
    const changes = replacement(view.state, q, replace.value, all);
    if (changes === 'limit') {
      message.textContent = t('replaceTooLong');
      return;
    }
    if (!changes) {
      findNext(view);
      return;
    }
    view.dispatch({
      changes,
      selection: { anchor: changes.from + changes.insert.length },
      annotations: [
        isolateHistory.of('full'),
        Transaction.userEvent.of(all ? 'input.replace.all' : 'input.replace'),
      ],
    });
    if (!all) findNext(view);
    replace.focus();
  }
  function draw() {
    const state = view.state,
      q = getSearchQuery(state),
      sel = state.selection.main;
    message.textContent = q.search && !q.valid ? t('invalidPattern') : '';
    if (!composing && search.value !== q.search) search.value = q.search;
    matchCase.setAttribute('aria-pressed', String(q.caseSensitive));
    word.setAttribute('aria-pressed', String(q.wholeWord));
    regex.setAttribute('aria-pressed', String(q.regexp));
    let total = 0,
      current = 0;
    if (q.valid)
      for (const m of hits(state, q)) {
        total++;
        if (sel.from === m.from && sel.to === m.to) current = total;
      }
    count.textContent = total
      ? String(current) + ' / ' + total
      : q.search
        ? t('searchNoResults')
        : '0 / 0';
    toggle.disabled = state.readOnly;
    if (state.readOnly) {
      second.hidden = true;
      toggle.setAttribute('aria-expanded', 'false');
    }
    prev.disabled = next.disabled = !total;
    once.disabled = every.disabled = !total || state.readOnly;
  }
  dom.addEventListener('compositionstart', () => {
    composing = true;
  });
  dom.addEventListener('compositionend', () => {
    composing = false;
    commit();
  });
  search.addEventListener('input', commit);
  replace.addEventListener('input', () => {
    message.textContent = '';
  });
  dom.addEventListener('keydown', (e) => {
    if (composing || e.isComposing || e.keyCode === 229) return;
    const caret =
      e.target === search
        ? ([search.selectionStart, search.selectionEnd, search.selectionDirection] as const)
        : null;
    if (e.key === 'Enter' && (e.target === search || e.target === replace)) {
      e.preventDefault();
      if (e.target === replace) apply(false);
      else (e.shiftKey ? findPrevious : findNext)(view);
    } else if (e.ctrlKey && e.key.toLowerCase() === 'h') {
      e.preventDefault();
      expand(true);
    } else if (runScopeHandlers(view, e, 'search-panel')) e.preventDefault();
    // Explicit navigation (Enter, F3, Mod-G) may select the input too.
    if (caret && e.defaultPrevented && view.root.activeElement === search)
      search.setSelectionRange(caret[0], caret[1], caret[2] ?? undefined);
  });
  return {
    dom,
    top: true,
    mount() {
      search.focus();
      search.select();
      draw();
    },
    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.selectionSet ||
        update.startState.readOnly !== update.state.readOnly ||
        getSearchQuery(update.startState) !== getSearchQuery(update.state)
      )
        draw();
    },
  };
}

/** Open replace on demand. Ctrl+F still uses CodeMirror's normal search binding. */
export function openFind(view: EditorView, replace = false) {
  openSearchPanel(view);
  if (replace)
    view.dom.querySelector<HTMLButtonElement>('.memo-replace-toggle[aria-expanded=false]')?.click();
}
