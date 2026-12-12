import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const chrome = process.env.CHROME_BIN || ({
  win32: 'C:/Program Files/Google/Chrome/Application/chrome.exe',
  darwin: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
})[process.platform] || 'google-chrome';

const sandbox = mkdtempSync(join(tmpdir(), 'unlost-ui-'));
try {
  const page = join(sandbox, 'index.html');
  const html = readFileSync(new URL('../ui/index.html', import.meta.url), 'utf8');
  writeFileSync(page, html.replace('<head>', '<head><script src="ui.js"></script>'));
  copyFileSync(new URL('./ui.js', import.meta.url), join(sandbox, 'ui.js'));
  for (const file of ['app.js', 'styles.css']) {
    copyFileSync(new URL('../ui/' + file, import.meta.url), join(sandbox, file));
  }
  const dom = execFileSync(chrome, [
    '--headless', '--dump-dom', '--disable-extensions', '--no-first-run',
    '--user-data-dir=' + join(sandbox, 'profile'),
    pathToFileURL(page).href,
  ], { encoding: 'utf8', timeout: 30000, windowsHide: true });
  if (!dom.includes('>Unlost UI checks passed</body>')) throw new Error(dom);
  console.log('Unlost UI checks passed');
} finally {
  rmSync(sandbox, { recursive: true, force: true, maxRetries: 3 });
}
