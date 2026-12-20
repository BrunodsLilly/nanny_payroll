// End-to-end check of the encrypted AWS copy, in headless Chromium, with no real AWS calls: the
// API and Cognito's managed login are stubbed with Playwright request routing (small fakes
// below that follow the real API's rules), and any request to another outside host fails.
// Usage: OUT=site-cloud NANNY_API_URL=https://api.test.example \
//          NANNY_COGNITO_DOMAIN=https://auth.test.example NANNY_COGNITO_CLIENT_ID=test-client \
//          ./scripts/build-site.sh && node e2e/cloud.test.mjs
// All data is synthetic.
import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';
import { chromium } from 'playwright';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';

const API = 'https://api.test.example';
const AUTH = 'https://auth.test.example';
const CLIENT_ID = 'test-client';
const root = new URL(`../${process.env.SITE || 'site-cloud'}/`, import.meta.url).pathname;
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
const b64url = (buf) => Buffer.from(buf).toString('base64url');

// ---- Fake Cognito: managed login (code + PKCE) and the token endpoint. ----
const cognito = {
  signInAs: 'writer', // which account the next sign-in is
  codes: new Map(), // code -> { challenge, redirect, group }
  tokens: new Map(), // access token -> group
  refresh: new Map(), // refresh token -> group
  authorizeRequests: [],
  n: 0,
  issue(group) {
    const access = `h.${b64url(JSON.stringify({ sub: `user-${group}`, 'cognito:groups': [group], n: ++this.n }))}.sig`;
    const refresh = `refresh-${group}-${this.n}`;
    this.tokens.set(access, group);
    this.refresh.set(refresh, group);
    return { access_token: access, refresh_token: refresh, id_token: 'unused', token_type: 'Bearer', expires_in: 3600 };
  },
};
const CORS = { 'access-control-allow-origin': '*', 'access-control-allow-methods': 'GET, PUT, DELETE, POST',
  'access-control-allow-headers': 'authorization, content-type', 'access-control-max-age': '600' };
const json = (route, status, body) => route.fulfill({ status, headers: { ...CORS, 'content-type': 'application/json' },
  body: JSON.stringify(body) });

async function auth(route) {
  const req = route.request();
  const u = new URL(req.url());
  if (req.method() === 'OPTIONS') return route.fulfill({ status: 204, headers: CORS });
  if (u.pathname === '/oauth2/authorize') {
    cognito.authorizeRequests.push(u);
    const p = u.searchParams;
    const code = `code-${++cognito.n}`;
    cognito.codes.set(code, { challenge: p.get('code_challenge'), redirect: p.get('redirect_uri'), group: cognito.signInAs });
    const back = `${p.get('redirect_uri')}?code=${code}&state=${encodeURIComponent(p.get('state'))}`;
    return route.fulfill({ status: 302, headers: { location: back } });
  }
  if (u.pathname === '/oauth2/token' && req.method() === 'POST') {
    const f = new URLSearchParams(req.postData() || '');
    if (f.get('client_id') !== CLIENT_ID) return json(route, 400, { error: 'invalid_client' });
    if (f.get('grant_type') === 'authorization_code') {
      const c = cognito.codes.get(f.get('code'));
      cognito.codes.delete(f.get('code'));
      const s256 = b64url(createHash('sha256').update(f.get('code_verifier') || '').digest());
      if (!c || c.challenge !== s256 || c.redirect !== f.get('redirect_uri')) return json(route, 400, { error: 'invalid_grant' });
      return json(route, 200, cognito.issue(c.group));
    }
    if (f.get('grant_type') === 'refresh_token') {
      const g = cognito.refresh.get(f.get('refresh_token'));
      return g ? json(route, 200, { ...cognito.issue(g), refresh_token: undefined }) : json(route, 400, { error: 'invalid_grant' });
    }
  }
  if (u.pathname === '/logout') return route.fulfill({ status: 302, headers: { location: u.searchParams.get('logout_uri') } });
  fail(`unexpected Cognito call ${req.method()} ${u}`);
  return json(route, 400, {});
}

// ---- Fake API: the same rules as crates/adapters/api-server. ----
const api = { objects: new Map(), calls: [] }; // "space/id" -> Buffer
const ids = (space) => [...api.objects.keys()].filter((k) => k.startsWith(`${space}/`)).map((k) => k.slice(space.length + 1)).sort();
async function apiRoute(route) {
  const req = route.request();
  const u = new URL(req.url());
  const method = req.method();
  if (method === 'OPTIONS') return route.fulfill({ status: 204, headers: CORS });
  const group = cognito.tokens.get(((await req.allHeaders()).authorization || '').replace(/^Bearer /, ''));
  api.calls.push({ method, path: u.pathname, group });
  if (!group) return json(route, 401, { error: 'sign in first' });
  const m = /^\/v1\/(owner|nanny)(?:\/([0-9a-f]{32}))?$/.exec(u.pathname);
  if (!m) return json(route, 400, { error: 'bad path' });
  const [, space, id] = m;
  const write = method === 'PUT' || method === 'DELETE';
  if (!(group === 'writer' || (group === 'reader' && space === 'nanny' && !write))) return json(route, 403, { error: 'not allowed' });
  const key = `${space}/${id}`;
  if (!id && method === 'GET') {
    const after = u.searchParams.get('after');
    return json(route, 200, { ids: ids(space).filter((i) => !after || i > after) });
  }
  if (method === 'PUT') {
    const body = req.postDataBuffer() || Buffer.alloc(0);
    if (body.length < 32 || body.subarray(0, 4).toString('latin1') !== 'NPE1') return json(route, 400, { error: 'not sealed' });
    api.objects.set(key, body);
    return route.fulfill({ status: 204, headers: CORS });
  }
  if (method === 'DELETE') { api.objects.delete(key); return route.fulfill({ status: 204, headers: CORS }); }
  if (method === 'GET') {
    const b = api.objects.get(key);
    return b ? route.fulfill({ status: 200, headers: { ...CORS, 'content-type': 'application/octet-stream' }, body: b })
      : json(route, 404, { error: 'no such object' });
  }
  return json(route, 405, {});
}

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

const browser = await chromium.launch();
const outside = [];
const consoleErrors = [];
async function newPage() {
  const ctx = await browser.newContext({ viewport: { width: 900, height: 1000 }, acceptDownloads: true });
  await ctx.route('**/*', (route) => {
    const u = route.request().url();
    if (u.startsWith(url)) return route.continue();
    outside.push(u);
    return route.abort();
  });
  await ctx.route(`${API}/**`, apiRoute);
  await ctx.route(`${AUTH}/**`, auth);
  const page = await ctx.newPage();
  page.on('console', (m) => { if (m.type() === 'error') { consoleErrors.push(m.text()); console.log('console error:', m.text()); } });
  page.on('pageerror', (e) => { consoleErrors.push(e.message); console.log('page error:', e.message); });
  page.on('dialog', (d) => d.accept());
  return { ctx, page };
}
const until = async (page, what, fn, ms = 10000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) { if (await fn()) return true; await page.waitForTimeout(50); }
  fail(`timed out waiting: ${what}`);
  return false;
};
const sealedOnly = (what) => {
  const plain = ['Test Employee', 'Test Household', 'private note', '2026-06', 'run-', 'Pay statement', '%PDF'];
  const leaks = [...api.objects.entries()].filter(([, b]) => plain.some((p) => b.includes(p)));
  check(leaks.length === 0 && [...api.objects.values()].every((b) => b.subarray(0, 4).toString() === 'NPE1'),
    `${what}: every object is an NPE1 envelope with no plaintext (${api.objects.size} objects)`);
};

async function recordWeek(page, date, hours, note = '') {
  await page.goto(url + '#/');
  await page.waitForSelector('#run-form');
  await page.fill('input[name=pay_date]', date);
  await page.fill('input[name=hours]', hours);
  if (note) await page.fill('input[name=note]', note);
  await page.waitForFunction(() => /^\$/.test(document.querySelector('#net')?.textContent || ''));
  await page.click('text=Save this week');
  await page.waitForSelector('text=Pay statement');
}

async function signIn(page, group, button) {
  cognito.signInAs = group;
  await page.click(button);
}

// ---------- The owner ----------
const owner = await newPage();
let page = owner.page;
await page.goto(url + '#/settings');
await page.fill('input[name=hourly_rate]', '25');
await page.fill('input[name=employee_name]', 'Test Employee');
await page.fill('input[name=employer_name]', 'Test Household');
await page.click('text=Save settings');
await page.waitForSelector('#run-form');
await recordWeek(page, '2026-06-05', '40', 'private note');
await page.goto(url + '#/settings');
await page.waitForSelector('#cloud >> text=Sign in to the cloud copy');
check(api.calls.length === 0 && cognito.authorizeRequests.length === 0, 'nothing is sent to AWS before signing in');

// 1. Sign in (code + PKCE), back on settings.
await signIn(page, 'writer', '#cloud >> text=Sign in to the cloud copy');
await page.waitForSelector('#cloud >> text=Set up the cloud copy');
const a = cognito.authorizeRequests[0].searchParams;
check(a.get('response_type') === 'code' && a.get('client_id') === CLIENT_ID && a.get('redirect_uri') === url
  && a.get('code_challenge_method') === 'S256' && /^[A-Za-z0-9_-]{43}$/.test(a.get('code_challenge') || '')
  && (a.get('state') || '').length >= 16, 'sign-in uses the code flow with a PKCE S256 challenge and a random state');
check(page.url() === url + '#/settings', `the code is not left in the address bar (${page.url()})`);

// 2. Set up: the recovery code must be confirmed.
await page.click('#cloud >> text=Set up the cloud copy');
const code = (await page.textContent('#recovery-code code')).trim();
check(/^([0-9A-Z]{4}-){13}[0-9A-Z]{4}$/.test(code), `a recovery code of 14 groups is shown (${code.length} chars)`);
await page.fill('input[name=last]', 'XXXX');
await page.click('text=I wrote it down');
await page.waitForSelector('text=That is not the last group');
check(api.objects.size === 0, 'a wrong confirmation saves nothing');
await page.fill('input[name=last]', code.split('-').pop().toLowerCase());
await page.click('text=I wrote it down');
await page.waitForSelector('text=Her sign-in link');
check(await page.isVisible('.qr svg'), 'her link is shown as a QR code');
const herLink = (await page.textContent('#her-link')).trim();
check(herLink.startsWith(url + '#/mine?key='), 'her link opens her page with her key in the fragment');
await until(page, 'first sync', () => ids('owner').length === 7 && ids('nanny').length === 3);
check(ids('owner').length === 7 && ids('nanny').length === 3, `owner space: 6 files + keys; her space: years, index, 1 statement (${ids('owner').length}, ${ids('nanny').length})`);
sealedOnly('after set-up');

// 3. Another week goes up by itself.
await recordWeek(page, '2026-06-12', '30');
await until(page, 'second statement', () => ids('nanny').length === 4);
await page.goto(url + '#/settings');
await page.waitForSelector('#cloud >> text=Everything is in the cloud.');
check(ids('nanny').length === 4, 'a new week adds her statement');

// ---------- The employee's phone ----------
const nanny = await newPage();
const her = nanny.page;
await her.goto(herLink);
await her.waitForSelector('text=Sign in to see your statements');
check(her.url() === url + '#/mine', `her key leaves the address bar at once (${her.url()})`);
await signIn(her, 'reader', 'button[data-action=cloud-signin]');
await her.waitForSelector('text=2026 so far');
const rows = await her.locator('tbody tr').count();
check(rows === 2, `her page lists her 2 statements (${rows})`);
check(await her.isVisible('text=2026-06-06 to 2026-06-12'), 'each row shows its pay period');
const [download] = await Promise.all([her.waitForEvent('download'), her.locator('button[data-action=mine-pdf]').last().click()]);
const pdf = await (async () => { const s = await download.createReadStream(); const parts = []; for await (const c of s) parts.push(c); return Buffer.concat(parts); })();
const text = await pdfText(pdf);
check(pdf.subarray(0, 5).toString() === '%PDF-' && text.includes('Pay date 2026-06-05') && text.includes('Test Employee'),
  `her PDF downloads and opens (${download.suggestedFilename()})`);
check(!text.includes('private note'), 'her copy leaves out the owner\'s note');
const herCalls = api.calls.filter((c) => c.group === 'reader');
check(herCalls.length > 0 && herCalls.every((c) => c.method === 'GET' && c.path.startsWith('/v1/nanny/')),
  `her browser only reads her own space (${herCalls.length} calls)`);
const herStore = await her.evaluate(async () => {
  const db = await new Promise((res, rej) => { const r = indexedDB.open('nanny-payroll'); r.onsuccess = () => res(r.result); r.onerror = rej; });
  const keys = await new Promise((res) => { const r = db.transaction('settings').objectStore('settings').getAllKeys(); r.onsuccess = () => res(r.result); });
  db.close();
  return keys;
});
check(JSON.stringify(herStore) === '["cloud-nanny-key"]', `her browser holds only her key (${JSON.stringify(herStore)})`);

// ---------- Owner replaces her key ----------
const before = new Set(ids('nanny'));
await page.click('#cloud >> text=Replace her key');
await page.waitForSelector('text=Her sign-in link');
await until(page, 'her space rewritten', () => ids('nanny').length === 4 && ids('nanny').every((i) => !before.has(i)));
check(ids('nanny').every((i) => !before.has(i)), 'replacing her key rewrites her space under new ids');
const newLink = (await page.textContent('#her-link')).trim();
check(newLink !== herLink, 'her link changes');
await her.goto(url + '#/mine');
await her.reload();
await her.waitForSelector('text=No pay statements yet');
check(true, 'the old key no longer finds anything');

// ---------- A new browser restores with the recovery code ----------
const fresh = await newPage();
page = fresh.page;
await page.goto(url + '#/settings');
await page.waitForSelector('#cloud >> text=Sign in to the cloud copy');
await signIn(page, 'writer', '#cloud >> text=Sign in to the cloud copy');
await page.waitForSelector('#cloud >> text=Set up the cloud copy');
await page.fill('input[name=code]', 'AAAA-' + code.slice(5));
await page.click('text=Restore keys');
await page.waitForSelector('#flash >> .bad, #flash >> text=code', { timeout: 5000 }).catch(() => {});
check(!(await page.isVisible('#cloud >> text=Sync now')), 'a mistyped recovery code is refused');
await page.fill('input[name=code]', code.toLowerCase().replaceAll('-', ' '));
await page.click('text=Restore keys');
await page.waitForSelector('#cloud >> text=Restore this browser from the cloud');
await page.click('#cloud >> text=Restore this browser from the cloud');
await page.waitForSelector('text=2 weeks saved in this browser');
await page.goto(url + '#/history');
check((await page.locator('text=2026-06-12').count()) > 0, 'the payroll is back in the new browser');

// After her key is replaced, her old key looks for objects that are gone: the API answers 404,
// which Chromium logs as a failed resource load. Nothing else may show up.
const unexpected = consoleErrors.filter((e) => !/status of 404/.test(e));
check(unexpected.length === 0, `no console errors or CSP violations (${unexpected.length})`);
check(outside.length === 0, `no request to any other outside host (${outside.join(', ')})`);

await browser.close();
server.close();
console.log(failures ? `${failures} failure(s)` : 'all passed');
process.exit(failures ? 1 : 0);
