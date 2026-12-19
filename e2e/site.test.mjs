// End-to-end check of the built site in headless Chromium, using the real IndexedDB adapter.
// Usage: ./scripts/build-site.sh && node e2e/site.test.mjs   (needs the `playwright` package)
// SITE=<folder> tests another build (default: site). With or without a Google Drive client id
// built in, Drive stays off until the owner connects, so no request may leave the site.
// Records a week, reloads, finds it still there, exports a backup, restores it in a fresh
// browser profile, and fails on any console error or Content-Security-Policy violation.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';
import { chromium } from 'playwright';

const root = new URL(`../${process.env.SITE || 'site'}/`, import.meta.url).pathname;
const types = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.css': 'text/css',
  '.svg': 'image/svg+xml', '.png': 'image/png', '.webmanifest': 'application/manifest+json', '.json': 'application/json' };
const server = createServer(async (req, res) => {
  const path = normalize(decodeURIComponent(new URL(req.url, 'http://x').pathname)).replace(/^\/+/, '');
  try {
    const body = await readFile(join(root, path === '' ? 'index.html' : path));
    res.writeHead(200, { 'content-type': types[extname(path)] || 'text/html' });
    res.end(body);
  } catch { res.writeHead(404); res.end(); }
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const url = `http://127.0.0.1:${server.address().port}/`;
const shots = process.env.SHOTS;

let failures = 0;
const check = (ok, what) => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`); if (!ok) failures++; };

const browser = await chromium.launch();
async function open(state) {
  const ctx = await browser.newContext({ acceptDownloads: true, storageState: state, viewport: { width: 900, height: 1000 } });
  const page = await ctx.newPage();
  page.on('console', (m) => { if (m.type() === 'error') { console.log('console error:', m.text()); failures++; } });
  page.on('pageerror', (e) => { console.log('page error:', e.message); failures++; });
  page.on('dialog', (d) => d.accept());
  const outside = [];
  page.on('request', (r) => { if (!r.url().startsWith(url)) outside.push(r.url()); });
  await page.goto(url);
  return { ctx, page, outside };
}

const { ctx, page, outside } = await open();
await page.waitForSelector('text=Start here');
check(true, 'first visit asks for settings');

await page.goto(url + '#/settings');
await page.fill('input[name=hourly_rate]', '25');
await page.fill('input[name=employee_name]', 'Test Employee');
await page.fill('input[name=employer_name]', 'Test Household');
await page.click('text=Save settings');
await page.waitForSelector('#run-form');
check(true, 'settings saved, pay form shown');

await page.fill('input[name=pay_date]', '2026-06-05');
await page.fill('input[name=hours]', '40');
// $1,000.00 gross - 62.00 SS - 14.50 Medicare - 13.00 SDI - 78.08 federal - 24.53 CA (domain test).
await page.waitForFunction(() => document.querySelector('#net')?.textContent === '$807.89');
check(true, 'live preview shows net pay');
if (shots) await page.screenshot({ path: `${shots}/1-pay.png`, fullPage: true });
await page.click('text=Save this week');
await page.waitForSelector('text=Pay statement');
check(await page.isVisible('text=Test Household'), 'statement shows employer name');
if (shots) await page.screenshot({ path: `${shots}/2-statement.png`, fullPage: true });

await page.reload();
await page.goto(url + '#/history');
await page.waitForSelector('text=2026-06-05');
check(true, 'week is still there after reload (IndexedDB)');

await page.goto(url + '#/year/2026');
await page.waitForSelector('text=W-2 figures');
check(await page.isVisible('td.num >> text=$1,000.00'), 'year summary shows gross wages');
if (shots) await page.screenshot({ path: `${shots}/3-year.png`, fullPage: true });

await page.goto(url + '#/backup');
const [dl] = await Promise.all([page.waitForEvent('download'), page.click('text=Download backup')]);
const backupText = await readFile(await dl.path(), 'utf8');
const backup = JSON.parse(backupText);
check(backup.format === 'nanny-payroll-backup' && backup.runs.length === 1, 'backup downloads with one week');

await page.setInputFiles('input[data-import=csv]', { name: 'past.csv', mimeType: 'text/csv',
  buffer: Buffer.from('pay_date,hours,amount_sent\n2026-01-09,40,800\n2026-01-16,32,\n') });
await page.waitForSelector('text=3 weeks saved');
check(true, 'CSV import adds past weeks');
check(outside.length === 0, `no requests leave the site (${outside.length})`);
await ctx.close();

const fresh = await open();
await fresh.page.waitForSelector('text=Start here');
await fresh.page.goto(url + '#/backup');
await fresh.page.setInputFiles('input[data-import=backup]',
  { name: 'backup.json', mimeType: 'application/json', buffer: Buffer.from(backupText) });
await fresh.page.waitForSelector('text=1 weeks saved');
await fresh.page.goto(url + '#/history');
await fresh.page.waitForSelector('text=2026-06-05');
check(true, 'backup restores into a fresh browser');
await fresh.ctx.close();

await browser.close();
server.close();
console.log(failures ? `${failures} failure(s)` : 'all passed');
process.exit(failures ? 1 : 0);
