/* Profito phone remote: service worker (only registered on HTTPS or localhost; a plain-HTTP home network cannot use one).
 * It keeps the app shell so the page opens instantly and says "I cannot find your computer" instead of a browser error offline.
 * It never touches /api/, /ws or /r/: money and state always come live from the computer, and nothing signed is ever cached. */
const CACHE = "profito-shell-v1";
self.addEventListener("install", (e) => { self.skipWaiting(); });
self.addEventListener("activate", (e) => { e.waitUntil(caches.keys().then((ks) => Promise.all(ks.filter((k) => k !== CACHE).map((k) => caches.delete(k)))).then(() => self.clients.claim())); });
self.addEventListener("fetch", (e) => {
  const u = new URL(e.request.url);
  if (e.request.method !== "GET" || u.origin !== location.origin || /^\/(api|r)\//.test(u.pathname) || u.pathname === "/ws") return;
  e.respondWith(fetch(e.request).then((r) => { if (r.ok) { const c = r.clone(); caches.open(CACHE).then((x) => x.put(e.request, c)); } return r; }).catch(() => caches.match(e.request).then((m) => m || caches.match("/"))));
});
