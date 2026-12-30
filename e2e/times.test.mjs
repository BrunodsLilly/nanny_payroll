// End-to-end check of arrival and departure times in headless Chromium: today's two taps on a
// fixed clock, lateness against the usual start, a correction, a day added by hand, the hours
// filled into the pay week, the times file carried to a second browser, and the backup.
// Usage: ./scripts/build-site.sh && node e2e/times.test.mjs   (SITE=<folder>, default: site)
// All data is synthetic. SHOTS=<folder> saves screenshots.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';
import { chromium } from 'playwright';

const root = new URL(`../${process.env.SITE || 'site'}/`, import.meta.url).pathname;
const types = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.css': 'text/css',
  '.svg': 'image/svg+xml', '.png': 'image/png', '.webmanifest': 'application/manifest+json' };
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
async function open() {
  const ctx = await browser.newContext({ acceptDownloads: true, timezoneId: 'America/Los_Angeles',
    viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
  const page = await ctx.newPage();
  page.setDefaultTimeout(10000);
  page.on('console', (m) => { if (m.type() === 'error') { console.log('console error:', m.text()); failures++; } });
  page.on('pageerror', (e) => { console.log('page error:', e.message); failures++; });
  page.on('dialog', (d) => d.accept());
  // Friday, June 5, 2026, 8:12 in the morning in San Diego.
  await page.clock.setFixedTime(new Date('2026-06-05T08:12:30-07:00'));
  await page.goto(url);
  await page.waitForSelector('text=Start here');
  return page;
}
async function settings(page) {
  await page.goto(url + '#/settings');
  await page.fill('input[name=hourly_rate]', '25');
  await page.fill('input[name=usual_start]', '08:00');
  await page.click('text=Save settings');
  await page.waitForSelector('#run-form');
}
const shot = async (page, name) => { if (shots) await page.screenshot({ path: `${shots}/${name}.png`, fullPage: true }); };

const page = await open();
await settings(page);
await shot(page, 't1-before');
await page.click('button[data-action=arrived]');
await page.waitForSelector('.today >> text=12 min late');
check(await page.isVisible('.today >> text=8:12 AM'), 'one tap records the arrival, 12 minutes after the usual start');
check(!(await page.isVisible('button[data-action=arrived]')), 'the arrival cannot be tapped twice');
await shot(page, 't2-arrived');
await page.waitForSelector('#times-hint >> text=a time is missing');
check(true, 'the pay form says today has no departure yet');

await page.clock.setFixedTime(new Date('2026-06-05T16:12:00-07:00'));
await page.reload();
await page.fill('input[name=note]', 'half typed');
await page.click('button[data-action=left]');
await page.waitForSelector('.today >> text=4:12 PM');
check(true, 'the departure is recorded, and the arrival survived a reload');
check(await page.inputValue('input[name=note]') === 'half typed', 'a tap leaves the half-typed pay form alone');
await page.clock.setFixedTime(new Date('2026-06-06T07:55:00-07:00'));
await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
await page.waitForSelector('button[data-action=arrived]');
check(true, 'a page left open overnight offers the new day');
await page.clock.setFixedTime(new Date('2026-06-05T16:12:00-07:00'));

await page.goto(url + '#/times/new');
await page.waitForSelector('form[data-form=workday]');
await page.fill('input[name=date]', '2026-06-04');
await page.fill('input[name=arrived]', '08:00');
await page.fill('input[name=left]', '07:00');
await page.click('form[data-form=workday] button[type=submit]');
await page.waitForSelector('.flash.bad >> text=after the arrival');
check(true, 'a departure before the arrival is refused');
await page.fill('input[name=left]', '17:30');
await page.fill('input[name=note]', 'stayed for bath');
await page.click('form[data-form=workday] button[type=submit]');
await page.waitForSelector('text=Week of 2026-06-01');
check((await page.textContent('#punctuality')).includes('late 1 of 2 days, 12 minutes in all'), 'the Times page sums up lateness');
check(await page.getAttribute('nav a[href="#/times"]', 'aria-current') === 'page', 'Times is in the nav and marked');
await page.setViewportSize({ width: 360, height: 780 });
check(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth
  && [...document.querySelectorAll('.scroll')].every((e) => e.scrollWidth <= e.clientWidth)), 'the Times page fits a phone');
await page.setViewportSize({ width: 390, height: 844 });
await shot(page, 't3-times');

await page.click('a[href="#/times/2026-06-05"] >> nth=-1');
await page.waitForSelector('text=Correct Fri, 2026-06-05');
await shot(page, 't4-correct');
await page.fill('input[name=arrived]', '08:06');
await page.click('form[data-form=workday] button[type=submit]');
await page.waitForSelector('table >> text=6 min late');
check(true, 'a time can be corrected');

await page.goto(url + '#/');
// 8 h 06 m + 9 h 30 m = 17.6 hours, half an hour past 9 on Thursday.
await page.click('button[data-action=use-times]');
check(await page.inputValue('input[name=hours]') === '17.6' && await page.inputValue('input[name=daily_overtime]') === '0.5',
  'the recorded hours fill the pay week');
await page.waitForSelector('#net');
await shot(page, 't5-pay');

await page.goto(url + '#/times');
await page.waitForSelector('button[data-action=share-times]');
const [csv] = await Promise.all([page.waitForEvent('download'), page.click('button[data-action=share-times]')]);
const text = await readFile(await csv.path(), 'utf8');
check(csv.suggestedFilename() === 'Arrival times 2026-06-05.csv' && text.includes('2026-06-05,08:06,16:12,08:00,"",486,6'),
  'the times download as CSV');
await page.goto(url + '#/backup');
const [dl] = await Promise.all([page.waitForEvent('download'), page.click('text=Download backup')]);
const backup = await readFile(await dl.path(), 'utf8');
check(JSON.parse(backup).workdays.length === 2, 'the backup holds the times');

const other = await open();
await settings(other);
await other.goto(url + '#/times');
await other.waitForSelector('text=No times yet');
await other.setInputFiles('input[data-import=times]', { name: 'times.csv', mimeType: 'text/csv', buffer: Buffer.from(text) });
await other.waitForSelector('text=2 days added');
check(await other.isVisible('text=stayed for bath'), 'the times file opens in a second browser');
await other.goto(url + '#/times/2026-06-04');
await other.click('button[data-action=delete-workday]');
await other.waitForSelector('text=Week of 2026-06-01');
check(!(await other.isVisible('text=stayed for bath')), 'a day can be deleted');
await other.goto(url + '#/backup');
await other.setInputFiles('input[data-import=backup]', { name: 'b.json', mimeType: 'application/json', buffer: Buffer.from(backup) });
await other.waitForSelector('text=Done.');
await other.goto(url + '#/times');
await other.waitForSelector('text=stayed for bath');
check(true, 'restoring a backup brings the times back');

await browser.close();
server.close();
console.log(failures ? `${failures} failure(s)` : 'all passed');
process.exit(failures ? 1 : 0);
