// Offline cache: serve the app's own files from cache, refresh them in the background.
// Never sees pay data, which lives in IndexedDB.
const CACHE = 'nanny-payroll-v1';
const FILES = ['./', 'index.html', 'style.css', 'boot.js', 'pkg/nanny_web.js', 'pkg/nanny_web_bg.wasm', 'manifest.webmanifest', 'icon.svg'];
self.addEventListener('install', (e) => e.waitUntil(caches.open(CACHE).then((c) => c.addAll(FILES))));
self.addEventListener('activate', (e) => e.waitUntil(
  caches.keys().then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))));
self.addEventListener('fetch', (e) => {
  // Only this site's own GET requests. Everything else, in particular the optional Google Drive
  // calls to https://www.googleapis.com (which carry the sign-in token), goes straight to the
  // network untouched: never cached, never answered from here.
  const url = new URL(e.request.url);
  if (e.request.method !== 'GET' || url.origin !== location.origin) return;
  // Cache by the URL without its fragment: a request keeps the fragment, and coming back from
  // Google's sign-in the fragment holds the access token, which must never be stored.
  url.hash = '';
  e.respondWith(caches.open(CACHE).then(async (c) => {
    const hit = await c.match(url.href);
    const fresh = fetch(e.request).then((r) => { if (r.ok) c.put(url.href, r.clone()); return r; }).catch(() => hit);
    return hit || fresh;
  }));
});
