// End-to-end check of the optional Google Drive copy, in headless Chromium, with no real Google
// calls: accounts.google.com and www.googleapis.com are stubbed with Playwright request routing
// (a small in-memory Drive below), and any request to another outside host fails the test.
// Usage: OUT=site-drive NANNY_GDRIVE_CLIENT_ID=test-client-id.apps.googleusercontent.com \
//          ./scripts/build-site.sh && node e2e/drive.test.mjs
// SITE=<folder> picks the build (default: site-drive). All data is synthetic.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';
import { chromium } from 'playwright';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';

const CLIENT_ID = 'test-client-id.apps.googleusercontent.com';
const root = new URL(`../${process.env.SITE || 'site-drive'}/`, import.meta.url).pathname;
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

let failures = 0;
const check = (ok, what) => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`); if (!ok) failures++; };
const fail = (what) => check(false, what);

// ---- A fake Google Drive: just the calls nanny_blob_gdrive makes. ----
const drive = {
  files: new Map(), // id -> { id, name, mimeType, parents, appProperties, trashed, content, bytes }
  tokens: new Set(),
  issued: [],
  next: 1,
  calls: [], // "METHOD path" for every authorized call
  uploads: 0,
  revoke() { this.tokens.clear(); },
  live() { return [...this.files.values()].filter((f) => !f.trashed); },
  byTag(tag) { return this.live().filter((f) => f.appProperties?.nanny_payroll === tag); },
  one(tag) { const f = this.byTag(tag); return f.length === 1 ? f[0] : null; },
};
const CORS = { 'access-control-allow-origin': '*', 'access-control-allow-methods': 'GET, POST, PATCH, DELETE',
  'access-control-allow-headers': 'authorization, content-type', 'access-control-max-age': '600' };
const json = (route, status, body) => route.fulfill({ status, headers: { ...CORS, 'content-type': 'application/json' },
  body: body === undefined ? '' : JSON.stringify(body) });
const unquote = (s) => s.replace(/\\(.)/g, '$1');

function parseMultipart(contentType, buf) {
  const boundary = /boundary=([^;]+)/.exec(contentType || '')?.[1];
  if (!boundary) throw new Error(`no boundary in ${contentType}`);
  const text = buf.toString('latin1');
  const parts = text.split(`--${boundary}`).slice(1, -1).map((p) => {
    const body = p.slice(p.indexOf('\r\n\r\n') + 4, p.length - 2); // drop the CRLF before the next boundary
    return Buffer.from(body, 'latin1');
  });
  if (parts.length !== 2) throw new Error(`expected 2 parts, got ${parts.length}`);
  return { meta: JSON.parse(parts[0].toString('utf8')), content: parts[1].toString('utf8'), bytes: parts[1] };
}

// The text of a PDF, whitespace collapsed.
async function pdfText(buf) {
  const task = getDocument({ data: new Uint8Array(buf), isEvalSupported: false });
  const doc = await task.promise;
  const parts = [];
  for (let i = 1; i <= doc.numPages; i++) {
    const content = await (await doc.getPage(i)).getTextContent();
    parts.push(content.items.map((it) => it.str).join(' '));
  }
  await task.destroy();
  return parts.join(' ').replace(/\s+/g, ' ');
}
const isPdf = (f) => !!f?.bytes && f.bytes.subarray(0, 5).toString('latin1') === '%PDF-' && f.mimeType === 'application/pdf';

async function googleApis(route) {
  const req = route.request();
  const u = new URL(req.url());
  const method = req.method();
  if (method === 'OPTIONS') return route.fulfill({ status: 204, headers: CORS });
  const auth = (await req.allHeaders()).authorization || '';
  if (!drive.tokens.has(auth.replace(/^Bearer /, ''))) return json(route, 401, { error: { code: 401, message: 'Invalid Credentials' } });
  drive.calls.push(`${method} ${u.pathname}`);
  const m = /^\/(upload\/)?drive\/v3\/files(?:\/([^/]+))?$/.exec(u.pathname);
  if (!m) { fail(`unexpected Drive path ${method} ${u.pathname}`); return json(route, 400, {}); }
  const [, upload, rawId] = m;
  const id = rawId && decodeURIComponent(rawId);
  const file = id && drive.files.get(id);
  if (!upload && !id && method === 'GET') {
    const q = u.searchParams.get('q') || '';
    const value = /value='((?:[^'\\]|\\.)*)'/.exec(q);
    const parent = /'((?:[^'\\]|\\.)*)' in parents/.exec(q);
    if (!/^appProperties has \{ key='nanny_payroll' and value='/.test(q) || !/trashed=false/.test(q) || !value) {
      fail(`unexpected query ${q}`);
    }
    const found = drive.byTag(unquote(value[1])).filter((f) => !parent || f.parents.includes(unquote(parent[1])));
    return json(route, 200, { files: found.map((f) => ({ id: f.id, parents: f.parents })) });
  }
  if (!upload && !id && method === 'POST') {
    const meta = JSON.parse(req.postDataBuffer().toString('utf8'));
    const f = { id: `f${drive.next++}`, name: meta.name, mimeType: meta.mimeType, parents: meta.parents || [],
      appProperties: meta.appProperties || {}, trashed: false, content: null };
    drive.files.set(f.id, f);
    return json(route, 200, { id: f.id });
  }
  if (!upload && id && method === 'GET') {
    const asksWho = (u.searchParams.get('fields') || '').includes('permissions(');
    const who = asksWho && { permissions: [{ type: 'user', role: 'owner', emailAddress: 'owner@example.com' }, ...(file?.shared || [])] };
    return file ? json(route, 200, { id: file.id, trashed: file.trashed, ...who }) : json(route, 404, { error: { code: 404, message: 'File not found' } });
  }
  if (!upload && id && method === 'DELETE') {
    if (!file) return json(route, 404, { error: { code: 404, message: 'File not found' } });
    drive.files.delete(id);
    return route.fulfill({ status: 204, headers: CORS });
  }
  if (upload && u.searchParams.get('uploadType') !== 'multipart') fail(`upload without multipart: ${u}`);
  if (upload && !id && method === 'POST') {
    const { meta, content, bytes } = parseMultipart(await req.headerValue('content-type'), req.postDataBuffer());
    const f = { id: `f${drive.next++}`, name: meta.name, mimeType: meta.mimeType, parents: meta.parents || [],
      appProperties: meta.appProperties || {}, trashed: false, content, bytes };
    drive.files.set(f.id, f);
    drive.uploads++;
    return json(route, 200, { id: f.id });
  }
  if (upload && id && method === 'PATCH') {
    if (!file) return json(route, 404, { error: { code: 404, message: 'File not found' } });
    const { meta, content, bytes } = parseMultipart(await req.headerValue('content-type'), req.postDataBuffer());
    if (meta.parents) fail('PATCH must move files with addParents/removeParents, not parents');
    Object.assign(file, { name: meta.name, mimeType: meta.mimeType, trashed: !!meta.trashed, content, bytes,
      appProperties: { ...file.appProperties, ...meta.appProperties } });
    const add = u.searchParams.get('addParents');
    const remove = u.searchParams.get('removeParents');
    if (remove) file.parents = file.parents.filter((p) => !remove.split(',').includes(p));
    if (add) file.parents.push(...add.split(','));
    drive.uploads++;
    return json(route, 200, { id: file.id });
  }
  fail(`unexpected Drive call ${method} ${u}`);
  return json(route, 400, {});
}

// ---- Google's sign-in page: checks the request, then sends the browser back with a token. ----
const authRequests = [];
async function accountsGoogle(route) {
  const u = new URL(route.request().url());
  authRequests.push(u);
  const p = u.searchParams;
  const token = `synthetic-token-${drive.issued.length + 1}-x7Kq`;
  drive.issued.push(token);
  drive.tokens.add(token);
  const back = `${p.get('redirect_uri')}#access_token=${token}&token_type=Bearer&expires_in=3600`
    + `&scope=${encodeURIComponent(p.get('scope'))}&state=${encodeURIComponent(p.get('state'))}`;
  return route.fulfill({ status: 302, headers: { location: back } });
}

const browser = await chromium.launch();
const ctx = await browser.newContext({ viewport: { width: 900, height: 1000 } });
const outside = [];
const driveResponses = [];
// Routes registered later win; the catch-all is first, so it only sees what the stubs do not.
await ctx.route('**/*', (route) => {
  const u = route.request().url();
  if (u.startsWith(url)) return route.continue();
  outside.push(u);
  return route.abort();
});
await ctx.route('https://www.googleapis.com/**', googleApis);
await ctx.route('https://accounts.google.com/**', accountsGoogle);

const page = await ctx.newPage();
const consoleErrors = [];
page.on('console', (m) => {
  if (m.type() !== 'error') return;
  consoleErrors.push(m.text());
  console.log(/status of 401/.test(m.text()) ? 'console (expected in step 7):' : 'console error:', m.text());
});
page.on('pageerror', (e) => { consoleErrors.push(e.message); console.log('page error:', e.message); });
page.on('dialog', (d) => d.accept());
page.on('response', (r) => { if (r.url().startsWith('https://www.googleapis.com/')) driveResponses.push(r); });

const until = async (what, fn, ms = 10000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) { if (await fn()) return true; await page.waitForTimeout(50); }
  fail(`timed out waiting: ${what}`);
  return false;
};
const driveSection = () => page.locator('#drive');
const allSaved = () => page.waitForSelector('#drive >> text=All files are saved to Drive.');

async function recordWeek(date, hours) {
  await page.goto(url + '#/');
  await page.waitForSelector('#run-form');
  await page.fill('input[name=pay_date]', date);
  await page.fill('input[name=hours]', hours);
  await page.fill('input[name=note]', 'private note');
  await page.waitForFunction(() => /^\$/.test(document.querySelector('#net')?.textContent || ''));
  await page.click('text=Save this week');
  await page.waitForSelector('text=Pay statement');
  return decodeURIComponent(new URL(page.url()).hash.replace('#/run/', ''));
}

async function connect(label) {
  await page.goto(url + '#/settings');
  await page.click(`#drive >> text=${label}`);
  await page.waitForURL((u) => u.href === url + '#/settings');
  await page.waitForSelector('#drive >> text=Connected.');
  await allSaved();
}

// 1. Settings, Drive off: no calls to Google.
await page.goto(url);
await page.waitForSelector('text=Start here');
await page.goto(url + '#/settings');
await page.fill('input[name=hourly_rate]', '25');
await page.fill('input[name=employee_name]', 'Test Employee');
await page.fill('input[name=employer_name]', 'Test Household');
await page.click('text=Save settings');
await page.waitForSelector('#run-form');
await page.goto(url + '#/settings');
await page.waitForSelector('#drive >> text=Connect Google Drive');
check(await driveSection().isVisible() && (await driveSection().textContent()).includes('pay statements, the year summaries and the CSV'),
  'settings show the Google Drive section, off, saying what is sent');
check(drive.calls.length === 0 && authRequests.length === 0, 'nothing is sent to Google before connecting');

// 2. Connect.
await connect('Connect Google Drive');
const auth = authRequests[0]?.searchParams;
check(authRequests[0]?.origin + authRequests[0]?.pathname === 'https://accounts.google.com/o/oauth2/v2/auth'
  && auth.get('client_id') === CLIENT_ID && auth.get('redirect_uri') === url && auth.get('response_type') === 'token'
  && auth.get('scope') === 'https://www.googleapis.com/auth/drive.file' && auth.get('include_granted_scopes') === 'true'
  && /^[0-9a-f]{32}$/.test(auth.get('state') || ''), 'sign-in request has the client id, redirect, token flow, drive.file scope and a random state');
check(page.url() === url + '#/settings', 'the token is not in the URL after connecting');
check(await page.isVisible('text=Google Drive connected'), 'page says Drive is connected');
check(!drive.one('file:backup'), 'a browser with no pay weeks writes no backup on connect');

// 3. Record a week: the six files, and her copy in a folder of its own.
const runId = await recordWeek('2026-06-05', '40');
await until('statement uploaded', () => drive.one(`file:statement/${runId}`)?.content);
await page.goto(url + '#/settings');
await allSaved();
const rootFolder = drive.one('root');
check(rootFolder?.name === 'Nanny payroll' && rootFolder.mimeType === 'application/vnd.google-apps.folder'
  && rootFolder.parents.length === 0, 'folder "Nanny payroll" created');
const y2026 = drive.one('folder:2026');
const statements = drive.one('folder:2026/Pay statements');
check(y2026?.name === '2026' && y2026.parents[0] === rootFolder.id, 'folder 2026 inside "Nanny payroll"');
check(statements?.name === 'Pay statements' && statements.parents[0] === y2026?.id, 'folder "Pay statements" inside 2026');
const backup = drive.one('file:backup');
const backupJson = JSON.parse(backup.content);
check(backup.name === 'nanny-payroll-backup.json' && backup.mimeType === 'application/json'
  && backupJson.format === 'nanny-payroll-backup' && backupJson.runs.length === 1 && backupJson.runs[0].id === runId,
  'nanny-payroll-backup.json holds the week');
const stmt = drive.one(`file:statement/${runId}`);
check(stmt.name === `2026-06-05 ${runId}.html` && stmt.parents[0] === statements.id && stmt.mimeType === 'text/html'
  && stmt.content.includes('Pay statement') && stmt.content.includes('Test Household') && stmt.content.includes('$807.89')
  && !/<script/i.test(stmt.content), `2026/Pay statements/2026-06-05 ${runId}.html is the statement (net $807.89, no scripts)`);
const summary = drive.one('file:year/2026/summary');
check(summary?.name === 'Year summary 2026.html' && summary.parents[0] === y2026.id && summary.content.includes('W-2 figures')
  && summary.content.includes('$1,000.00'), '2026/Year summary 2026.html has the W-2 figures');
const csv = drive.one('file:year/2026/csv');
check(csv?.name === 'Pay runs 2026.csv' && csv.parents[0] === y2026.id && csv.mimeType === 'text/csv'
  && csv.content.split('\n')[0].startsWith('pay_date,') && csv.content.includes('2026-06-05'), '2026/Pay runs 2026.csv has the week');
const stmtPdf = drive.one(`file:statement-pdf/${runId}`);
check(stmtPdf?.name === `2026-06-05 ${runId}.pdf` && stmtPdf.parents[0] === statements.id && isPdf(stmtPdf)
  && /Pay date 2026-06-05/.test(await pdfText(stmtPdf.bytes)) && (await pdfText(stmtPdf.bytes)).includes('Net pay $807.89'),
  `2026/Pay statements/2026-06-05 ${runId}.pdf is the statement as PDF (pay date, net $807.89)`);
const summaryPdf = drive.one('file:year/2026/summary-pdf');
check(summaryPdf?.name === 'Year summary 2026.pdf' && summaryPdf.parents[0] === y2026.id && isPdf(summaryPdf)
  && (await pdfText(summaryPdf.bytes)).includes('W-2 figures'), '2026/Year summary 2026.pdf has the W-2 figures');
const herFolder = drive.one('folder:/Pay statements and tax forms');
const herPdf = drive.one(`file:shared/${runId}`);
check(herFolder?.name === 'Pay statements and tax forms' && herFolder.parents.length === 0, 'her folder is beside "Nanny payroll", not in it');
const under = (id) => drive.live().filter((f) => f.parents.includes(id)).flatMap((f) => [f, ...under(f.id)]);
const herText = herPdf ? await pdfText(herPdf.bytes) : '';
check(under(herFolder.id).map((f) => f.name).join() === '2026,Pay statement 2026-06-05.pdf' && isPdf(herPdf)
  && herText.includes('Net pay $807.89') && !herText.includes('private note'), 'it holds only her statement PDF, without the private note');
check((await pdfText(stmtPdf.bytes)).includes('private note'), 'the private note is in the owner\'s copy');
check(drive.live().length === 12, `exactly 5 folders and 7 files in Drive (${drive.live().length})`);

// 3b. Settings says who can open her folder, and warns when it is not just her.
const access = async (what, text) => {
  await page.click('#drive >> text=Sync to Drive now');
  await page.waitForSelector(`#drive >> text=${text}`);
  check(true, what);
};
await page.waitForSelector('#drive-access >> text=Only you can open it.');
check(await page.getAttribute('text=Open her folder in Drive', 'href') === `https://drive.google.com/drive/folders/${herFolder.id}`, 'settings links to her folder');
herFolder.shared = [{ type: 'user', role: 'reader', emailAddress: 'her@example.com' }];
await access('settings says only she and the owner can open it', 'Only you and her@example.com can open it.');
herFolder.shared.push({ type: 'anyone', role: 'reader' });
await access('settings warns when her folder is open to a link', 'Other people can open this folder');
herFolder.shared.pop();
rootFolder.shared = [{ type: 'user', role: 'reader', emailAddress: 'her@example.com' }];
await access('settings warns when the owner\'s own folder is shared', 'Your own folder “Nanny payroll” is shared');
rootFolder.shared = [];

// 3c. Another browser with no pay weeks connects: the backup stays.
const bare = await browser.newContext();
await bare.route('**/*', (r) => (r.request().url().startsWith(url) ? r.continue() : r.abort()));
await bare.route('https://www.googleapis.com/**', googleApis);
await bare.route('https://accounts.google.com/**', accountsGoogle);
const phone = await bare.newPage();
const uploadsThen = drive.uploads;
await phone.goto(url + '#/settings');
await phone.click('#drive >> text=Connect Google Drive');
await phone.waitForSelector('#drive >> text=Connected.');
check(await phone.isVisible('text=This browser has no pay weeks yet'), 'an empty browser says it saves no backup');
await phone.fill('input[name=hourly_rate]', '25');
await phone.click('text=Save settings');
await phone.waitForSelector('#run-form');
await phone.waitForTimeout(500);
check(drive.uploads === uploadsThen && JSON.parse(drive.one('file:backup').content).runs.length === 1,
  'and the backup in Drive keeps its week');
await bare.close();
drive.issued.pop();

// 4. Delete the week: its statement goes.
await page.goto(url + `#/run/${runId}`);
await page.click('button[data-action=delete]');
await page.waitForURL(url + '#/history');
await until('statement removed', () => !drive.files.has(stmt.id));
await until('statement PDF removed', () => !drive.files.has(stmtPdf.id));
await until('her copy removed', () => !drive.files.has(herPdf.id));
await until('CSV rewritten', () => !drive.one('file:year/2026/csv')?.content.includes('2026-06-05'));
check(!drive.files.has(stmt.id) && !drive.files.has(stmtPdf.id), 'deleting the week deletes its statement and its PDF in Drive');
check(JSON.parse(drive.one('file:backup').content).runs.length === 0, 'backup in Drive has no weeks');

// 5. Reload: the token is gone; a week recorded now waits as pending.
await page.evaluate(() => navigator.serviceWorker.ready);
await page.reload();
await page.goto(url + '#/settings');
await page.waitForSelector('#drive >> text=Reconnect Google Drive');
check(await page.evaluate(() => !!navigator.serviceWorker.controller), 'the service worker controls the page after reload');
const callsBefore = drive.calls.length;
const run2 = await recordWeek('2026-06-12', '32');
await page.goto(url + '#/settings');
await page.waitForSelector('#drive >> text=Reconnect Google Drive');
const pendingText = await page.textContent('#drive-pending');
check(/^Not saved to Drive yet \([1-9]\d* files?\)$/.test(pendingText || ''), `pending count shown: "${pendingText}"`);
check(drive.calls.length === callsBefore, 'nothing is sent while signed out');

// 6. Reconnect: pending reaches 0.
const respBefore = driveResponses.length;
await connect('Reconnect Google Drive');
check(!(await page.isVisible('#drive >> text=Not saved to Drive yet')), 'after reconnecting nothing is pending');
check(drive.one(`file:statement/${run2}`)?.name === `2026-06-12 ${run2}.html`
  && drive.one(`file:statement-pdf/${run2}`)?.name === `2026-06-12 ${run2}.pdf`, 'the week recorded while signed out is in Drive, HTML and PDF');
const afterReload = driveResponses.slice(respBefore);
check(afterReload.length > 0 && afterReload.every((r) => !r.fromServiceWorker()),
  `Drive requests are not served by the service worker (${afterReload.length} checked)`);

// 7. Drive answers 401 (token revoked): reconnect asked, then everything written.
drive.revoke();
const run3 = await recordWeek('2026-06-19', '20');
await page.goto(url + '#/settings');
await page.waitForSelector('#drive >> text=Reconnect Google Drive');
check(/Not saved to Drive yet/.test(await page.textContent('#drive') || ''), 'a 401 leaves the change pending and asks to reconnect');
await connect('Reconnect Google Drive');
check(!!drive.one(`file:statement/${run3}`) && isPdf(drive.one(`file:statement-pdf/${run3}`)), 'after reconnecting the pending week is written');

// 8. Sync to Drive now: rewrites every file.
const uploadsBefore = drive.uploads;
await page.click('#drive >> text=Sync to Drive now');
await until('sync now uploads', () => drive.uploads - uploadsBefore >= 10);
await allSaved();
check(drive.uploads - uploadsBefore === 10, `"Sync to Drive now" rewrites all 10 files (${drive.uploads - uploadsBefore})`);
check(drive.live().length === 15, `no duplicates in Drive (${drive.live().length} items)`);

// 9. The token is only in memory.
const stored = await page.evaluate(async () => {
  const dump = { local: JSON.stringify({ ...localStorage }), session: JSON.stringify({ ...sessionStorage }), idb: '', caches: '' };
  const db = await new Promise((res, rej) => { const r = indexedDB.open('nanny-payroll'); r.onsuccess = () => res(r.result); r.onerror = rej; });
  for (const name of db.objectStoreNames) {
    const tx = db.transaction(name);
    const all = await new Promise((res) => { const r = tx.objectStore(name).getAll(); r.onsuccess = () => res(r.result); });
    const keys = await new Promise((res) => { const r = tx.objectStore(name).getAllKeys(); r.onsuccess = () => res(r.result); });
    dump.idb += JSON.stringify({ name, keys, all });
  }
  db.close();
  for (const k of await caches.keys()) {
    const c = await caches.open(k);
    for (const req of await c.keys()) dump.caches += req.url + (await (await c.match(req)).text());
  }
  return dump;
});
const leaked = drive.issued.filter((t) => Object.values(stored).some((v) => v.includes(t)) || page.url().includes(t));
check(drive.issued.length === 3 && leaked.length === 0 && stored.caches.includes(url + 'index.html'),
  'no token in the URL, localStorage, sessionStorage, IndexedDB or the service-worker cache (which is in use)');
check(stored.idb.includes('gdrive-sync') && stored.idb.includes('gdrive-on'), 'sync state and the on flag are in IndexedDB');

// 10. Disconnect: off again, state cleared, files stay in Drive.
const itemsBefore = drive.live().length;
await page.click('#drive >> text=Disconnect');
await page.waitForSelector('#drive >> text=Connect Google Drive');
check(await page.isVisible('text=The files already in your Drive stay there.'), 'disconnect says the files stay in Drive');
check(drive.live().length === itemsBefore, 'disconnect deletes nothing in Drive');
const idbAfter = await page.evaluate(async () => {
  const db = await new Promise((res, rej) => { const r = indexedDB.open('nanny-payroll'); r.onsuccess = () => res(r.result); r.onerror = rej; });
  const keys = await new Promise((res) => { const r = db.transaction('settings').objectStore('settings').getAllKeys(); r.onsuccess = () => res(r.result); });
  db.close();
  return keys;
});
check(JSON.stringify(idbAfter) === '["profile"]', `sync state cleared (${JSON.stringify(idbAfter)})`);
const callsAtOff = drive.calls.length;
await recordWeek('2026-06-26', '10');
await page.waitForTimeout(300);
check(drive.calls.length === callsAtOff, 'with Drive off again, a new week sends nothing');

// The 401 in step 7 is meant; Chromium logs it as a failed resource load.
const unexpected = consoleErrors.filter((e) => !/status of 401/.test(e));
check(unexpected.length === 0, `no console errors or CSP violations (${unexpected.length})`);
check(outside.length === 0, `no request to any other outside host (${outside.join(', ')})`);

await ctx.close();
await browser.close();
server.close();
console.log(failures ? `${failures} failure(s)` : 'all passed');
process.exit(failures ? 1 : 0);
