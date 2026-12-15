#!/usr/bin/env python3
"""Execute the site's JavaScript in an isolated browser and check rendered download URLs."""
import argparse
from functools import partial
from html.parser import HTMLParser
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading

ROOT = Path(__file__).resolve().parent.parent


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = {}
        self.backups = {}
        self.attributes = {}
        self.versions = {}
        self.main_version = ""
        self.release = None
        self.menu_hidden = None
        self.platform = None
        self.eyebrow = False
        self.brands = []
        self.brand_text = None

    def handle_starttag(self, tag, pairs):
        attrs = dict(pairs)
        if tag == "html":
            self.attributes = attrs
        if tag == "a" and "data-backup" in attrs:
            platform = attrs['data-backup']
            if platform in self.backups:
                raise ValueError('Duplicate backup link')
            self.backups[platform] = attrs.get('href')
        if tag == "a" and "data-platform" in attrs:
            platform = attrs["data-platform"]
            if platform in self.links:
                raise ValueError("Duplicate platform link")
            self.links[platform] = attrs.get("href")
            self.platform = platform if "data-version" not in attrs else None
            self.versions[platform] = attrs.get("data-version", "")
        if tag == "a" and "data-release-link" in attrs:
            self.release = attrs.get("href")
        if attrs.get("id") == "download-menu":
            self.menu_hidden = "hidden" in attrs
        if tag == "p" and ("data-release-version" in attrs or "eyebrow" in attrs.get("class", "").split()):
            self.eyebrow = True
        if tag == "span" and "data-brand-name" in attrs:
            self.brand_text = ""

    def handle_endtag(self, tag):
        if tag == "a":
            self.platform = None
        if tag == "p":
            self.eyebrow = False
        if tag == "span" and self.brand_text is not None:
            self.brands.append(self.brand_text.strip())
            self.brand_text = None

    def handle_data(self, value):
        if self.platform:
            self.versions[self.platform] += value
        if self.eyebrow:
            self.main_version += value
        if self.brand_text is not None:
            self.brand_text += value


class QuietHandler(SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/__check_controls":
            body = (Path(self.directory) / "index.html").read_text(encoding="utf-8")
            # Test-server instrumentation only: exercise existing DOM controls without
            # putting a testing API in the shipped website or changing release links.
            probe = """<script>
window.addEventListener('load', () => {
 const assert = (condition, message) => { if (!condition) throw new Error(message); };
 const links = () => [...document.querySelectorAll('[data-platform],[data-release-link],#primary-download')].map(a => a.href).join('|');
 const initial = links();
 try {
  for (const radio of document.querySelectorAll('#lang-switch input[name=lang]')) {
   radio.checked = true; radio.dispatchEvent(new Event('change', {bubbles:true}));
   if (document.documentElement.lang !== (radio.value === 'zh' ? 'zh-CN' : radio.value)) throw new Error('language did not change');
   if (links() !== initial) throw new Error('language changed download URLs');
   const label = document.querySelector('.primary-download:not([hidden]) span');
   const text = document.createRange();
   text.selectNodeContents(label);
   assert(text.getClientRects().length === 1, 'download label wrapped: ' + radio.value);
   assert(text.getBoundingClientRect().right <= document.getElementById('platform-toggle').getBoundingClientRect().left,
     'download label overlaps the menu toggle');
  }
  for (let i=0; i<2; i++) {
   const before = document.documentElement.dataset.theme;
   document.getElementById('theme-toggle').click();
   if (before === document.documentElement.dataset.theme || links() !== initial) throw new Error('theme changed URLs or did not toggle');
  }
  const toggle = document.getElementById('platform-toggle');
  const menu = document.getElementById('download-menu');
  toggle.click();
  assert(toggle.getAttribute('aria-expanded') === 'true' && !menu.hidden, 'platform menu did not open');
  document.activeElement.dispatchEvent(new KeyboardEvent('keydown', {key:'ArrowDown', bubbles:true}));
  assert(document.activeElement.dataset.platform === 'linux', 'menu arrow key did not move focus');
  document.activeElement.dispatchEvent(new KeyboardEvent('keydown', {key:'Escape', bubbles:true}));
  assert(menu.hidden && document.activeElement === toggle, 'Escape did not close the menu and restore focus');
  const cli = document.getElementById('cli-toggle');
  const dialog = document.getElementById('cli-panel');
  const anchors = document.querySelectorAll('#hero-title,#download-split,#download-caption,#unsupported,footer');
  const layout = () => [...anchors].map(el => {
   const {x, y} = el.getBoundingClientRect();
   return [x, y];
  }).join('|');
  const system = () => dialog.querySelector('[data-cli-system][aria-pressed="true"]');
  assert(!dialog.open && cli.getAttribute('aria-haspopup') === 'dialog' && cli.getAttribute('aria-controls') === dialog.id,
    'CLI trigger must announce a closed dialog');
  toggle.click();
  const beforeCli = layout();
  const popup = menu.getBoundingClientRect();
  const entry = cli.getBoundingClientRect();
  assert(popup.bottom <= entry.top || popup.top >= entry.bottom, 'platform menu covers the CLI trigger');
  cli.click();
  assert(menu.hidden && toggle.getAttribute('aria-expanded') === 'false', 'CLI left the platform menu open');
  assert(dialog.matches(':modal') && document.activeElement === system(), 'CLI did not focus the active platform in a modal');
  const checkCli = (os, host) => {
   const rows = dialog.querySelectorAll('[data-cli]:not([hidden])');
   assert(dialog.matches(':modal') && system().dataset.cliSystem === os && rows.length === 1 && rows[0].dataset.cli === os,
     'incorrect CLI platform: ' + os);
   const script = rows[0].querySelector('[data-script]');
   assert(script.hostname === host && rows[0].querySelector('[data-package]').hostname === host
     && rows[0].querySelector('code').textContent.includes(script.href), 'inconsistent CLI source: ' + host);
   assert(layout() === beforeCli && dialog.scrollWidth <= dialog.clientWidth, 'CLI moved the page or overflowed');
  };
  for (const os of ['windows', 'linux']) {
   dialog.querySelector(`[data-cli-system="${os}"]`).click();
   checkCli(os, 'memo.djhx.site');
   const alternate = dialog.querySelector(`[data-cli="${os}"] [data-alternate]`);
   alternate.click();
   checkCli(os, 'github.com');
   if (os === 'windows') alternate.click();
  }
  document.getElementById('cli-close').click();
  assert(!dialog.open && document.activeElement === cli && layout() === beforeCli, 'CLI close did not restore focus and layout');
  cli.click();
  checkCli('linux', 'github.com');
  assert(document.activeElement === system(), 'CLI did not focus the saved platform');
  // Synthetic key events do not invoke the browser's native Escape action.
  if (dialog.requestClose) dialog.requestClose();
  else document.getElementById('cli-close').click();
  assert(!dialog.open && document.activeElement === cli && layout() === beforeCli, 'CLI dismissal changed focus or layout');
  const desk = document.getElementById('desktop-editor');
  const phone = document.getElementById('phone-editor');
  document.querySelectorAll('#phone-list button')[1].click();
  assert(desk.value.startsWith('# Reading notes'), 'phone selection did not update the source');
  phone.value = '# Updated\\n\\n<img src=no>';
  phone.dispatchEvent(new Event('input'));
  const preview = document.getElementById('rendered-note');
  assert(desk.value === phone.value && preview.querySelector('h1')?.textContent === 'Updated'
    && !preview.querySelector('img') && preview.textContent.includes('<img src=no>'), 'phone edit or Markdown escaping failed');
  desk.value = 'x'.repeat(101);
  desk.dispatchEvent(new Event('input'));
  assert(desk.value.length === 100 && phone.value === desk.value
    && document.querySelectorAll('.note-count.is-full').length === 2, 'desktop edit or character limit failed');
  document.documentElement.dataset.memoControlsChecked = 'true';
 } catch (error) { document.documentElement.dataset.memoControlsChecked = error.message; }
});</script>"""
            encoded = body.replace("</body>", probe + "</body>").encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(encoded)))
            self.end_headers()
            self.wfile.write(encoded)
            return
        super().do_GET()

    def log_message(self, *_args):
        pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", help="Public URL; omit to serve the built local website")
    parser.add_argument("--manifest", type=Path, default=ROOT / "website/downloads.json")
    parser.add_argument("--browser", type=Path)
    parser.add_argument("--dark", action="store_true")
    parser.add_argument("--language", default="en-US")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--exercise-controls", action="store_true", help="Local build only: exercise language, theme, platform menu, CLI dialog, and note demo")
    args = parser.parse_args()
    browser = args.browser
    if not browser:
        candidates = [shutil.which("chromium"), shutil.which("google-chrome"),
                      "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
                      "C:/Program Files/Microsoft/Edge/Application/msedge.exe"]
        browser = next((Path(p) for p in candidates if p and Path(p).is_file()), None)
    if not browser or not browser.is_file():
        raise SystemExit("Specify an installed Chromium/Edge browser with --browser")
    data = json.loads(args.manifest.read_text(encoding="utf-8"))
    expected = {platform: f"https://memo.djhx.site/downloads/releases/v{item['version']}/{item['asset']}"
                for platform, item in data["platforms"].items()}
    local = ROOT / ".local/website-browser"
    local.mkdir(parents=True, exist_ok=True)
    # A fresh task profile never reads the developer's signed-in browser profile.
    profile = Path(tempfile.mkdtemp(prefix="check-", dir=local)).resolve()
    assert profile.is_relative_to(local.resolve())
    server = None
    url = args.url
    if url and args.exercise_controls:
        raise SystemExit("--exercise-controls uses the local test server; omit --url")
    if not url:
        directory = ROOT / "website/dist"
        if not (directory / "index.html").is_file():
            raise SystemExit("Build website/dist first")
        server = ThreadingHTTPServer(("127.0.0.1", 0), partial(QuietHandler, directory=str(directory)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_port}/" + ("__check_controls" if args.exercise_controls else "")
    command = [str(browser), "--headless=new", "--no-first-run", "--disable-gpu", "--disable-extensions",
               f"--user-data-dir={profile}", f"--lang={args.language}", f"--accept-lang={args.language}",
               "--virtual-time-budget=5000", "--dump-dom", url]
    if args.dark:
        command.insert(-1, "--force-dark-mode")
    try:
        result = subprocess.run(command, capture_output=True, encoding="utf-8", errors="replace", timeout=45)
    finally:
        if server:
            server.shutdown()
            server.server_close()
    page = Page()
    page.feed(result.stdout)
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(result.stdout, encoding="utf-8")
    errors = []
    brand = json.loads((ROOT / "website/brand.json").read_text(encoding="utf-8"))
    expected_brand = brand["zh-CN" if page.attributes.get("lang") == "zh-CN" else "en"]
    if not page.brands or any(name != expected_brand for name in page.brands):
        errors.append("rendered brand differs from the configured display name")
    if result.returncode or page.attributes.get("data-memo-ready") != "true":
        errors.append("current site JavaScript did not finish")
    for platform, expected_url in expected.items():
        if page.links.get(platform) != expected_url:
            errors.append(f"{platform}: rendered link {page.links.get(platform)!r} differs from release manifest")
        if data["platforms"][platform]["version"] not in page.versions.get(platform, "").split():
            errors.append(f"{platform}: rendered version differs from release manifest")
    expected_release = f"https://github.com/Koril33/djhx-memo/releases/tag/v{data['version']}"
    if args.url and page.release is None:
        # The online check can still validate an older deployment before the redesign goes live.
        for platform, item in data["platforms"].items():
            backup = f"https://github.com/Koril33/djhx-memo/releases/download/v{item['version']}/{item['asset']}"
            if page.backups.get(platform) != backup:
                errors.append(f"{platform}: backup link differs from release manifest")
    elif page.release != expected_release or page.backups or page.menu_hidden is not True:
        errors.append("expected one release link and a closed platform menu")
    if page.main_version.strip() != "v" + data["version"]:
        errors.append("rendered main version differs from release manifest")
    if set(page.links) != set(expected):
        errors.append("platform set differs from release manifest")
    if args.dark and page.attributes.get("data-theme") != "dark":
        errors.append("dark theme did not apply")
    if args.exercise_controls and page.attributes.get("data-memo-controls-checked") != "true":
        errors.append("control checks failed: " + page.attributes.get("data-memo-controls-checked", "probe did not run"))
    if not args.exercise_controls:
        expected_language = args.language.split("-")[0]
        if page.release is not None:
            expected_language = "en" if expected_language == "en" else "zh-CN"
        elif expected_language == "zh":
            expected_language = "zh-CN"
        if page.attributes.get("lang") != expected_language:
            errors.append("requested language did not apply")
    if errors:
        raise SystemExit("FAIL browser download regression: " + "; ".join(errors))
    print(f"PASS executed JavaScript; three distinct package URLs; lang={page.attributes.get('lang')}; theme={page.attributes.get('data-theme')}")


if __name__ == "__main__":
    main()
