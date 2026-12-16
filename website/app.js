import brand from './brand.json';
import { initCli } from './cli.js';
import { initDownloads } from './download-menu.js';
import { initDemo } from './note-demo.js';

const I18N = {
  zh: {
    title: brand['zh-CN'] + ' · 写下日常，留住想法',
    description: brand['zh-CN'] + ' 是一款本地优先、支持云同步的 Markdown 笔记应用。离线写作，按需同步，可在 Windows、Linux 和 Android 设备间使用。',
    socialDescription: '本地优先、支持云同步的开源 Markdown 笔记应用。',
    skip: '跳到主要内容',
    'nav.tools': '工具',
    'nav.lang': '切换语言',
    'nav.theme': '切换深浅模式',
    'hero.sub': '本地优先，按需云同步。',
    'cli.label': '命令行 mxm',
    'cli.title': '安装 mxm',
    'cli.close': '关闭',
    'cli.platform': '安装平台',
    'cli.copy': '复制命令',
    'cli.copied': '已复制',
    'cli.selected': '已选中，请手动复制',
    'cli.script': '查看脚本 ↗',
    'cli.get': '下载',
    'cli.backup': 'GitHub 备用',
    'cli.primary': '切回官网',
    'cli.update': '已安装？',
    'download.platform': '下载 {os} 版',
    'download.pick': '选择平台下载',
    'download.current': '当前系统',
    'download.unsupported': 'macOS 和 iOS 暂未支持。',
    'download.release': 'GitHub 备用下载与发布说明',
    'demo.desktop': '桌面应用示例',
    'demo.phone': '手机应用示例',
    'demo.tagline': '写下日常，留住想法',
    'demo.notes': '全部笔记',
    'demo.source': '源码',
    'demo.preview': '预览',
    'demo.saved': '已保存到本机',
    'demo.back': '返回笔记列表',
    'footer.platforms': 'Windows、Linux、Android，MIT 开源',
  },
  en: {
    title: brand.en + ' · Write down your day, keep your ideas',
    description: brand.en + ' is a local-first Markdown notebook. Write offline and sync on demand across Windows, Linux, and Android.',
    socialDescription: 'An open-source, local-first Markdown notebook with on-demand cloud sync.',
    skip: 'Skip to main content',
    'nav.tools': 'Tools',
    'nav.lang': 'Switch language',
    'nav.theme': 'Toggle theme',
    'hero.sub': 'Local-first, with sync when you want it.',
    'cli.label': 'CLI · mxm',
    'cli.title': 'Install mxm',
    'cli.close': 'Close',
    'cli.platform': 'Installation platform',
    'cli.copy': 'Copy command',
    'cli.copied': 'Copied',
    'cli.selected': 'Selected · Copy manually',
    'cli.script': 'View script ↗',
    'cli.get': 'Download',
    'cli.backup': 'Use GitHub',
    'cli.primary': 'Use official site',
    'cli.update': 'Already installed?',
    'download.platform': 'Download for {os}',
    'download.pick': 'Choose a platform',
    'download.current': 'Your system',
    'download.unsupported': 'macOS and iOS aren’t supported yet.',
    'download.release': 'GitHub mirror and release notes',
    'demo.desktop': 'Desktop app preview',
    'demo.phone': 'Mobile app preview',
    'demo.tagline': 'Write down your day, keep your ideas',
    'demo.notes': 'All notes',
    'demo.source': 'Source',
    'demo.preview': 'Preview',
    'demo.saved': 'Saved on this device',
    'demo.back': 'Back to notes',
    'footer.platforms': 'Windows, Linux, Android. MIT licensed',
  },
};

const STORAGE = { lang: 'djhx-memo:lang', theme: 'djhx-memo:theme' };
const root = document.documentElement;

function load(key) {
  try { return localStorage.getItem(key); } catch { return null; }
}

function save(key, value) {
  try { localStorage.setItem(key, value); } catch { /* Browsing preferences still work for this page. */ }
}

function detectLang() {
  const candidates = [load(STORAGE.lang), ...(navigator.languages || []), navigator.language];
  return candidates.map(value => value?.toLowerCase().split('-')[0])
    .find(value => Object.hasOwn(I18N, value)) || 'zh';
}

function applyLang(lang) {
  const dict = I18N[lang];
  root.lang = lang === 'zh' ? 'zh-CN' : 'en';
  for (const element of document.querySelectorAll('[data-i18n]')) {
    element.textContent = dict[element.dataset.i18n];
  }
  for (const element of document.querySelectorAll('[data-i18n-aria]')) {
    element.setAttribute('aria-label', dict[element.dataset.i18nAria]);
  }
  for (const element of document.querySelectorAll('[data-brand-name]')) {
    element.textContent = brand[root.lang];
  }
  document.title = dict.title;
  document.querySelector('meta[name="description"]').content = dict.description;
  document.querySelector('meta[property="og:title"]').content = dict.title;
  document.querySelector('meta[property="og:description"]').content = dict.socialDescription;
}

function initTheme() {
  const prefersDark = matchMedia('(prefers-color-scheme: dark)');
  const toggle = document.getElementById('theme-toggle');
  let selected = load(STORAGE.theme);
  if (selected !== 'light' && selected !== 'dark') selected = null;

  function applyTheme(theme) {
    root.dataset.theme = theme;
    toggle.setAttribute('aria-pressed', String(theme === 'dark'));
    document.querySelector('meta[name="theme-color"]').content = theme === 'dark' ? '#0c0e0e' : '#f2f3f1';
  }

  applyTheme(selected || (prefersDark.matches ? 'dark' : 'light'));
  prefersDark.addEventListener('change', event => {
    if (!selected) applyTheme(event.matches ? 'dark' : 'light');
  });
  toggle.addEventListener('click', () => {
    selected = root.dataset.theme === 'dark' ? 'light' : 'dark';
    applyTheme(selected);
    save(STORAGE.theme, selected);
  });
}

const setDownloadLanguage = initDownloads();
const setDemoLanguage = initDemo();
const setCliLanguage = initCli();

function setLanguage(lang) {
  applyLang(lang);
  setDownloadLanguage(I18N[lang]['download.platform']);
  setDemoLanguage(lang);
  setCliLanguage(I18N[lang]);
}

const lang = detectLang();
for (const radio of document.querySelectorAll('#lang-switch input[name="lang"]')) {
  radio.checked = radio.value === lang;
  radio.addEventListener('change', () => {
    if (!radio.checked) return;
    setLanguage(radio.value);
    save(STORAGE.lang, radio.value);
  });
}
setLanguage(lang);
initTheme();
root.dataset.memoReady = 'true';
