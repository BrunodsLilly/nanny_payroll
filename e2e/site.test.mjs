// End-to-end check of the built site in headless Chromium, using the real IndexedDB adapter.
// Usage: ./scripts/build-site.sh && node e2e/site.test.mjs   (needs the `playwright` package)
// SITE=<folder> tests another build (default: site). With or without a Google Drive client id
// built in, Drive stays off until the owner connects, so no request may leave the site.
// Records a week, downloads its statement, the year summary and the year's statements as PDF
// and the year's CSV (PDF text read back with pdfjs-dist), reloads, finds it still there,
// sets fake identity for tax forms and downloads the W-2 copies and the W-2/W-3 entry sheet,
// exports a backup, restores it in a fresh browser profile, and fails on any console error or
// Content-Security-Policy violation.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';
import { chromium } from 'playwright';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';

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

// The text of a PDF, whitespace collapsed, and its page count.
async function pdfText(buf) {
  const task = getDocument({ data: new Uint8Array(buf), isEvalSupported: false });
  const doc = await task.promise;
  const parts = [];
  for (let i = 1; i <= doc.numPages; i++) {
    const content = await (await doc.getPage(i)).getTextContent();
    parts.push(content.items.map((it) => it.str).join(' '));
  }
  const pages = doc.numPages;
  await task.destroy();
  return { text: parts.join(' ').replace(/\s+/g, ' '), pages };
}

// Click, wait for the download, and return its file name and bytes.
async function download(page, selector) {
  const [dl] = await Promise.all([page.waitForEvent('download'), page.click(selector)]);
  return { name: dl.suggestedFilename(), bytes: await readFile(await dl.path()) };
}

const isPdf = (b) => b.subarray(0, 5).toString('latin1') === '%PDF-';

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
const runId = decodeURIComponent(new URL(page.url()).hash.replace('#/run/', ''));

const stmtPdf = await download(page, 'button[data-action=download-pdf]');
const stmtText = await pdfText(stmtPdf.bytes);
check(stmtPdf.name === `Pay statement 2026-06-05 ${runId}.pdf` && isPdf(stmtPdf.bytes) && stmtText.pages === 1
  && stmtText.text.includes('Pay date 2026-06-05') && stmtText.text.includes('Net pay $807.89')
  && stmtText.text.includes('Test Household'),
  `statement downloads as "${stmtPdf.name}", a PDF with the pay date and net pay`);

await page.goto(url + '#/downloads');
await page.waitForSelector('text=Downloads');
check(await page.getAttribute('nav a[href="#/downloads"]', 'aria-current') === 'page', 'Downloads is in the nav and marked');
if (shots) await page.screenshot({ path: `${shots}/2b-downloads.png`, fullPage: true });
const yearPdf = await download(page, 'button[data-action=download-year-pdf][data-year="2026"]');
const yearText = await pdfText(yearPdf.bytes);
check(yearPdf.name === 'Year summary 2026.pdf' && isPdf(yearPdf.bytes) && yearText.text.includes('2026 summary')
  && yearText.text.includes('W-2 figures') && yearText.text.includes('Net pay $0.00 $807.89 $0.00 $0.00 $807.89') && yearText.text.includes('$1,000.00'),
  `year summary downloads as "${yearPdf.name}", a PDF with the net pay and W-2 figures`);
const allPdf = await download(page, 'button[data-action=download-statements-pdf][data-year="2026"]');
const allText = await pdfText(allPdf.bytes);
check(allPdf.name === 'Pay statements 2026.pdf' && isPdf(allPdf.bytes) && allText.pages === 1
  && allText.text.includes('Pay date 2026-06-05') && allText.text.includes('Net pay $807.89'),
  `the year's statements download as "${allPdf.name}", one PDF with the pay date and net pay`);
const csvFile = await download(page, 'button[data-action=download-csv][data-year="2026"]');
const csvText = csvFile.bytes.toString('utf8');
check(csvFile.name === 'Pay runs 2026.csv' && csvText.split('\n')[0].startsWith('pay_date,')
  && csvText.includes('2026-06-05') && csvText.split('\n').filter((l) => l.trim()).length === 2,
  `the year's pay runs download as "${csvFile.name}", holding the week`);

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
// Tax forms (docs/designs/2026-12-19-tax-forms.md, step 5). Fake identity values only.
// Three 2026 weeks now: $1,000.00 + $1,000.00 + $800.00 = $2,800.00 of wages.
await page.goto(url + '#/downloads');
await page.waitForSelector('text=Tax forms 2026');
check(await page.isVisible('text=Missing for tax forms') && await page.isVisible('li >> text=Employer EIN')
  && await page.isVisible('li >> text=Employee SSN last 4'),
  'Downloads lists what is missing for tax forms');
check(await page.isVisible('section:has-text("Missing for tax forms") a[href="#/settings"]'),
  'the missing list links to Settings');
await page.goto(url + '#/settings');
await page.waitForSelector('input[name=employer_ein]');
await page.fill('input[name=employer_ein]', '00-000000');
await page.click('text=Save settings');
await page.waitForSelector('.flash.bad >> text=EIN');
check(true, 'a malformed EIN is refused');
await page.fill('input[name=employer_ein]', '00-0000000');
for (const who of ['employer', 'employee']) {
  await page.fill(`input[name=${who}_street]`, '1 Test Street');
  await page.fill(`input[name=${who}_city]`, 'Testville');
  await page.fill(`input[name=${who}_state]`, 'CA');
  await page.fill(`input[name=${who}_zip]`, '90000');
}
await page.fill('input[name=employer_state_id]', '00000000');
await page.fill('input[name=employee_ssn_last4]', '0000');
await page.click('text=Save settings');
await page.waitForSelector('#run-form');
check(true, 'identity for tax forms saved in Settings');
await page.goto(url + '#/downloads');
await page.waitForSelector('text=Tax forms 2026');
check(!(await page.isVisible('text=Missing for tax forms')), 'the missing list clears once everything is set');
if (shots) await page.screenshot({ path: `${shots}/2c-tax-forms.png`, fullPage: true });
const w2Pdf = await download(page, 'button[data-action=download-w2-pdf][data-year="2026"]');
const w2Text = await pdfText(w2Pdf.bytes);
check(w2Pdf.name === 'W-2 2026 employee copies.pdf' && isPdf(w2Pdf.bytes) && w2Text.pages >= 4
  && w2Text.text.includes("Copy B, To Be Filed With Employee's FEDERAL Tax Return.")
  && w2Text.text.includes('XXX-XX-0000') && w2Text.text.includes('00-0000000')
  && w2Text.text.includes('1 Wages, tips, other compensation $2,800.00') && w2Text.text.includes('Test Household'),
  `the W-2 employee copies download as "${w2Pdf.name}", a PDF with the copies and the wages`);
const entryPdf = await download(page, 'button[data-action=download-w2-entry-pdf][data-year="2026"]');
const entryText = await pdfText(entryPdf.bytes);
check(entryPdf.name === 'W-2 W-3 entry sheet 2026.pdf' && isPdf(entryPdf.bytes)
  && entryText.text.includes('Hshld. emp.') && entryText.text.includes('1 Wages, tips, other compensation 2800.00'),
  `the W-2 and W-3 entry sheet downloads as "${entryPdf.name}", with the household marker and the wages`);
check(!/\d{3}-\d{2}-\d{4}/.test(w2Text.text + entryText.text), 'no full SSN in either PDF');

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

// A bonus on a pay week (docs/designs/2026-12-31-bonus-line.md), in its own browser context so the
// totals above stay as they are. 2027, $25.00 an hour, 40 hours, SDI 1.4%, $1,000.00 bonus:
// $2,000.00 gross and $1,442.45 net (domain test).
const extra = await open();
const b = extra.page;
await b.waitForSelector('text=Start here');
await b.goto(url + '#/settings');
await b.fill('input[name=hourly_rate]', '25');
await b.fill('input[name=sdi]', '1.4');
await b.click('text=Save settings');
await b.waitForSelector('#run-form');
await b.fill('input[name=pay_date]', '2027-01-08');
await b.fill('input[name=bonus]', '1000');
await b.waitForSelector("#preview >> text=A bonus is paid with a week's pay.");
check(true, 'a bonus with no hours is refused');
await b.fill('input[name=hours]', '40');
await b.fill('input[name=bonus]', '-5');
await b.click('text=Save this week');
await b.waitForSelector("#flash >> text=The bonus can't be less than zero.");
check(await b.isVisible('#run-form'), 'a negative bonus is refused and not saved');
await b.fill('input[name=bonus]', '1000');
await b.waitForFunction(() => document.querySelector('#net')?.textContent === '$1,442.45');
const bonusRow = (scope) => b.locator(`${scope} tr`, { hasText: 'Bonus' }).allTextContents();
check((await bonusRow('#preview')).join() === 'Bonus$1,000.00', 'the preview shows the bonus and taxes it');
await b.click('text=Save this week');
await b.waitForSelector('text=Pay statement');
check((await bonusRow('.statement')).join() === 'Bonus$1,000.00', 'the saved statement shows the bonus');
await b.click('.actions >> text=Edit');
await b.waitForSelector('#run-form');
check(await b.inputValue('input[name=bonus]') === '1000.00', 'editing the week shows its bonus');
await b.fill('input[name=note]', 'Synthetic note');
await b.click('text=Save changes');
await b.waitForSelector('text=Synthetic note');
check((await bonusRow('.statement')).join() === 'Bonus$1,000.00'
  && await b.isVisible('.statement >> text=$1,442.45'), 'the bonus is still there after the edit');
await extra.ctx.close();

await browser.close();
server.close();
console.log(failures ? `${failures} failure(s)` : 'all passed');
process.exit(failures ? 1 : 0);
