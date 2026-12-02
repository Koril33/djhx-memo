const MAX_LENGTH = 100;
const NOTES = {
  zh: [
    { title: '周末小记', text: '# 周末小记\n\n窗外下过一场雨。\n\n## 今天想做的事\n\n- [x] 读几页书\n- [ ] 整理照片\n\n```py\nprint("Hello")\n```' },
    { title: '读书摘录', text: '# 读书摘录\n\n把喜欢的段落留下来。\n\n- 慢慢来，比较快\n- 写下来，才算想过\n- [ ] 下周再读一遍' },
    { title: '代码片段', text: '# 代码片段\n\n## 配置\n\n```json\n{ "sync": "manual" }\n```' },
  ],
  en: [
    { title: 'Weekend notes', text: '# Weekend notes\n\nIt rained today.\n\n- [x] Read a bit\n- [ ] Sort photos\n\n```py\nprint("Hi")\n```' },
    { title: 'Reading notes', text: '# Reading notes\n\nPassages worth keeping.\n\n- Slow is smooth\n- Write it down\n- [ ] Reread next week' },
    { title: 'Code snippets', text: '# Code snippets\n\n## Config\n\n```json\n{ "sync": "manual" }\n```' },
  ],
};

const FENCE = /^```/;
const HEADING = /^(#+)(?:[ \t]+(.*)|$)/;
const TASK = /^- \[([ xX])\] (.*)/;
const BULLET = /^- (.*)/;

function describe(note) {
  let title;
  let summary;
  let inCode = false;
  for (const line of note.text.split('\n')) {
    if (FENCE.test(line)) {
      inCode = !inCode;
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading && !inCode) {
      title ??= heading[2]?.trim() || '';
    } else if (line.trim() && !heading) {
      summary ??= line.replace(/^- (?:\[[ xX]\] )?/, '');
    }
  }
  return { title: title || note.title, summary: summary ?? '' };
}

function element(tag, text = '') {
  const node = document.createElement(tag);
  node.textContent = text;
  return node;
}

function renderMarkdown(text, preview) {
  const output = document.createDocumentFragment();
  let code = null;
  let list = null;
  let listType;

  function finishCode() {
    output.append(element('pre', code.join('\n')));
    code = null;
  }

  for (const line of text.split('\n')) {
    if (FENCE.test(line)) {
      if (code) finishCode();
      else code = [];
      list = null;
      continue;
    }
    if (code) {
      code.push(line);
      continue;
    }

    const task = TASK.exec(line);
    const bullet = BULLET.exec(line);
    if (task || bullet) {
      const type = task ? 'task-list' : 'bullet-list';
      if (!list || listType !== type) {
        list = element('ul');
        list.className = listType = type;
        output.append(list);
      }
      const item = element('li');
      if (task) {
        const marker = element('span');
        marker.className = 'task-marker';
        marker.setAttribute('aria-hidden', 'true');
        item.className = 'task';
        item.classList.toggle('is-done', task[1] !== ' ');
        item.append(marker, element('span', task[2]));
      } else {
        item.textContent = bullet[1];
      }
      list.append(item);
      continue;
    }

    list = null;
    const heading = HEADING.exec(line);
    if (heading && heading[1].length <= 3) {
      output.append(element('h' + heading[1].length, heading[2]));
    } else if (line.trim()) {
      output.append(element('p', line));
    }
  }
  if (code) finishCode();
  preview.replaceChildren(output);
}

function buildList(container, onSelect) {
  return NOTES.zh.map((_, index) => {
    const item = element('button');
    const title = element('strong');
    const summary = element('small');
    item.type = 'button';
    item.className = 'note';
    item.append(title, summary);
    item.addEventListener('click', () => onSelect(index));
    container.append(item);
    return { item, title, summary };
  });
}

export function initDemo() {
  const stage = document.getElementById('preview-stage');
  const desktop = stage.querySelector('.desktop-preview');
  const phone = stage.querySelector('.phone-preview');
  const preview = document.getElementById('rendered-note');
  const phoneListPage = document.getElementById('phone-list-page');
  const detail = document.getElementById('phone-detail');
  const phoneTitle = document.getElementById('phone-note-title');
  const back = document.getElementById('phone-back');
  const editors = ['desktop', 'phone'].map(device => ({
    input: document.getElementById(device + '-editor'),
    count: document.getElementById(device + '-count'),
  }));
  let selected = 0;
  let notes;

  const desktopList = buildList(document.getElementById('desktop-list'), select);
  const phoneList = buildList(document.getElementById('phone-list'), index => {
    select(index);
    showPhoneDetail(true);
    back.focus({ preventScroll: true });
  });

  function select(index) {
    selected = index;
    render();
  }

  function showPhoneDetail(show) {
    phoneListPage.inert = show;
    detail.inert = !show;
    phone.toggleAttribute('data-detail', show);
  }

  function render(sender) {
    const text = notes[selected].text;
    const labels = notes.map(describe);
    for (const [index, label] of labels.entries()) {
      for (const { title, summary } of [desktopList[index], phoneList[index]]) {
        title.textContent = label.title;
        summary.textContent = label.summary;
      }
      desktopList[index].item.setAttribute('aria-pressed', String(index === selected));
      if (index === selected) phoneList[index].item.setAttribute('aria-current', 'true');
      else phoneList[index].item.removeAttribute('aria-current');
    }
    for (const { input, count } of editors) {
      if (input !== sender && input.value !== text) input.value = text;
      count.textContent = text.length + '/' + MAX_LENGTH;
      count.classList.toggle('is-full', text.length === MAX_LENGTH);
    }
    phoneTitle.textContent = labels[selected].title;
    renderMarkdown(text, preview);
  }

  for (const { input } of editors) {
    input.addEventListener('input', () => {
      const text = input.value.slice(0, MAX_LENGTH);
      if (text !== input.value) input.value = text;
      notes[selected].text = text;
      render(input);
    });
  }
  back.addEventListener('click', () => {
    showPhoneDetail(false);
    phoneList[selected].item.focus({ preventScroll: true });
  });
  for (const [name, window] of [['desktop', desktop], ['phone', phone]]) {
    const bringForward = () => { stage.dataset.front = name; };
    window.addEventListener('pointerdown', bringForward);
    window.addEventListener('focusin', bringForward);
  }

  return lang => {
    notes = NOTES[lang];
    render();
    stage.hidden = false;
  };
}
