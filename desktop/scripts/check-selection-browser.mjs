// Use the Web test installation for browsers, but bundle the desktop editor's own dependencies.
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';

const webRequire = createRequire(new URL('../../web/package.json', import.meta.url));
const { chromium, webkit } = webRequire('@playwright/test');
const entry = 'virtual:selection-fixture';
const bundle = await build({
  root: fileURLToPath(new URL('..', import.meta.url)),
  configFile: false,
  plugins: [
    {
      name: 'selection-fixture',
      resolveId: (id) => (id === entry ? id : null),
      load: (id) =>
        id === entry
          ? `
      import { EditorState } from '@codemirror/state';
      import { EditorView } from '@codemirror/view';
      import { drawnSelection } from '/src/lib/drawn-selection.ts';
      window.fixture = { EditorState, EditorView, drawnSelection };
    `
          : null,
    },
  ],
  build: { write: false, rolldownOptions: { input: entry } },
});

async function checkSelection(fallback) {
  const { EditorState, EditorView, drawnSelection } = window.fixture;
  document.body.style.setProperty('--editor-selection', '#425c4d');
  const check = (ok, message) => {
    if (!ok) throw new Error(message);
  };
  const settle = () =>
    new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  const state = (anchor, head) =>
    EditorState.create({
      doc: '首甲\n\n乙尾',
      selection: { anchor, head },
      extensions: [drawnSelection, EditorView.lineWrapping],
    });
  const editor = () => new EditorView({ parent: document.body, state: state(1, 5) });
  const view = editor();
  const visible = (selector) =>
    getComputedStyle(view.dom.querySelector(selector)).visibility === 'visible';
  await settle();
  if (fallback) {
    check(visible('.cm-selectionLayer'), 'CodeMirror fallback hidden');
    check(!view.dom.querySelector('.memo-selection-break'), 'duplicate fallback markers');
    view.destroy();
    return;
  }
  const ranges = () => [...(CSS.highlights.get('memo-editor-selection') ?? [])];
  check(!visible('.cm-selectionLayer'), 'full-width background still visible');
  check(ranges().length === 1 && ranges()[0].toString() === '甲乙', 'wrong text endpoints');
  const marks = view.dom.querySelectorAll('.memo-selection-break');
  check(
    marks.length === 2 && visible('.memo-selection-break'),
    'missing selected LF or empty line',
  );
  for (const [i, pos] of [2, 3].entries()) {
    const rect = marks[i].getBoundingClientRect();
    const end = view.coordsAtPos(pos, -1);
    check(
      Math.abs(rect.left - end.left) < 1 &&
        Math.abs(rect.top - end.top) < 1 &&
        rect.width > 0 &&
        rect.width < 10,
      'misplaced LF',
    );
  }
  check(getComputedStyle(marks[0]).backgroundColor === 'rgb(66, 92, 77)', 'missing LF color');
  view.dom.style.width = '90px';
  const paragraph = 'a short sentence '.repeat(6);
  view.setState(
    EditorState.create({
      doc: paragraph,
      selection: { anchor: 0, head: paragraph.length },
      extensions: [drawnSelection, EditorView.lineWrapping],
    }),
  );
  await settle();
  check(ranges()[0].getClientRects().length > 1, 'expected a wrapped paragraph');
  check(!view.dom.querySelector('.memo-selection-break'), 'unexpected LF at a soft wrap');
  view.setState(state(1, 5));
  const other = editor();
  view.dispatch({ selection: { anchor: 5, head: 1 } });
  await settle();
  check(
    ranges().length === 2 && ranges().every((r) => r.toString() === '甲乙'),
    'lost editor range',
  );
  view.dispatch({ selection: { anchor: 2, head: 3 } });
  view.setState(state(0, 0));
  await settle();
  check(
    ranges().length === 1 && other.dom.contains(ranges()[0].startContainer),
    'stale range after switch',
  );
  check(!view.dom.querySelector('.memo-selection-break'), 'stale LF after switch');
  view.destroy();
  other.destroy();
  check(!CSS.highlights.has('memo-editor-selection'), 'leaked highlight after destroy');
}

for (const engine of [chromium, webkit]) {
  const browser = await engine.launch();
  try {
    for (const fallback of [false, true]) {
      const page = await browser.newPage();
      if (fallback)
        await page.evaluate(() => {
          Object.defineProperty(window, 'Highlight', { value: undefined });
        });
      await page.addScriptTag({ content: bundle.output.find((x) => x.isEntry).code });
      await page.evaluate(checkSelection, fallback);
      await page.close();
      console.log(engine.name(), fallback ? 'fallback' : 'custom highlights', 'passed');
    }
  } finally {
    await browser.close();
  }
}
