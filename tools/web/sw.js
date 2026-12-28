// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
// Service worker of the online demo (/app/ only): after one visit it opens without a network.
// `bundle_manifest.py site` writes BUILD: v (version + digest, the page's ?v=), files {path: sha256},
// core (kept at install). One cache per build, so code and data of two builds never meet.
const BUILD = null;
const PAGE_WAIT_MS = 6000; // a network that answers nothing must not hold the kept page
const ROOM = 128 * 1024 * 1024; // left free for the unsaved work the editor keeps in IndexedDB
const scope = () => new URL(self.registration.scope);
// caches belong to the origin: the folder is in the name, so a second copy of the demo keeps its own
const PREFIX = `ddc-app:${scope().pathname}:`;
const NAME = PREFIX + BUILD.v;
const keyOf = (path) => new URL(path, scope()).href;
const others = async () => (await caches.keys()).filter((k) => k.startsWith(PREFIX) && k !== NAME);
// builds made before this one; a later one may be installing right now
const older = async () => {
  const all = (await caches.keys()).filter((k) => k.startsWith(PREFIX));
  return all.slice(0, Math.max(0, all.indexOf(NAME)));
};

async function sha(res) {
  const sum = await crypto.subtle.digest("SHA-256", await res.clone().arrayBuffer());
  return [...new Uint8Array(sum)].map((x) => x.toString(16).padStart(2, "0")).join("");
}

// the file of this build from the network, or an error: never another build's bytes under its name
async function fresh(path) {
  const url = `${keyOf(path)}?v=${BUILD.v}`;
  for (const cache of ["default", "reload"]) {
    const r = await fetch(url, { cache });
    if (r.ok && (await sha(r)) === BUILD.files[path]) return r;
  }
  throw new Error(`${path} is not the file of ${BUILD.v}`);
}

async function keep(path) {
  const cache = await caches.open(NAME);
  if (!(await cache.match(keyOf(path)))) await cache.put(keyOf(path), await fresh(path));
}

async function fill() {
  for (const path of BUILD.core) await keep(path);
  // what an earlier build had fetched on demand (languages, fonts) comes along
  for (const name of await others()) {
    const had = await (await caches.open(name)).keys();
    for (const req of had) {
      const path = req.url.slice(scope().href.length);
      if (BUILD.files[path] && !BUILD.core.includes(path)) await keep(path).catch(() => {});
    }
  }
}

async function install() {
  const { quota, usage } = (await self.navigator?.storage?.estimate?.()) ?? {};
  if (quota - usage < BUILD.size + ROOM) throw new Error("too little storage for an offline copy");
  // a build deployed a second time counts as the newest again, not as the oldest
  await caches.delete(NAME);
  try {
    try {
      await fill();
    } catch (e) {
      // no room: drop what is older than the build in use, try once more
      const stale = (await others()).slice(0, -1);
      if (e?.name !== "QuotaExceededError" || !stale.length) throw e;
      await caches.delete(NAME);
      for (const name of stale) await caches.delete(name);
      await fill();
    }
  } catch (e) {
    await caches.delete(NAME); // half a build is never served; the one before stays
    throw e;
  }
  await self.skipWaiting();
}

// only this worker's caches: IndexedDB holds the person's unsaved work and is never touched
async function activate() {
  for (const name of (await older()).slice(0, -1)) await caches.delete(name);
  await self.clients.claim();
}

async function kept(name, path) {
  if (!(await caches.has(name))) return undefined;
  return (await caches.open(name)).match(keyOf(path));
}

// The page comes from the network while there is one, so nobody is held on an old version. The kept
// one stands in only for no answer, a stalled body or a server error: a redirect or "gone" holds.
async function page(request) {
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), PAGE_WAIT_MS);
  let answer = null;
  try {
    answer = await fetch(request, { signal: stop.signal });
    if (answer.ok) return new Response(await answer.arrayBuffer(), answer);
    if (answer.status < 500) return answer;
  } catch {
    // offline
  } finally {
    clearTimeout(timer);
  }
  const own = await kept(NAME, "index.html");
  // a copy made through a redirect is refused for a navigation: hand over a plain response
  if (own) return new Response(own.body, own);
  return answer ?? fetch(request);
}

// a module import names no build itself; the script that imports it does
function buildOf(request) {
  for (const url of [request.url, request.referrer]) {
    const v = url && URL.canParse(url) && new URL(url).searchParams.get("v");
    if (v) return v;
  }
  return null;
}

// a URL without ?v= may sit in the browser's own cache from an earlier build (the host gives .js a
// week): the server is asked whether it changed
function ask(request) {
  return fetch(request, new URL(request.url).searchParams.has("v") ? {} : { cache: "no-cache" });
}

async function fromNetwork(request, path) {
  const r = await ask(request);
  if (!r.ok || !BUILD.files[path]) return r;
  if ((await sha(r)) !== BUILD.files[path]) return null;
  try {
    await (await caches.open(NAME)).put(keyOf(path), r.clone());
  } catch {
    // no room: it loads, it is just not kept
  }
  return r;
}

async function file(request, path) {
  const v = buildOf(request);
  // a page of another build (an open tab after an update, or a page newer than this worker)
  if (v && v !== BUILD.v) return (await kept(PREFIX + v, path)) ?? ask(request);
  if (v) return (await kept(NAME, path)) ?? (await fromNetwork(request, path)) ?? Response.error();
  // no build known: what the server has now, and the kept copy only without it
  try {
    return (await fromNetwork(request, path)) ?? ask(request);
  } catch (e) {
    let hit = await kept(NAME, path);
    for (const name of await others()) hit ??= await kept(name, path);
    if (hit) return hit;
    throw e;
  }
}

self.addEventListener("install", (e) => e.waitUntil(install()));
self.addEventListener("activate", (e) => e.waitUntil(activate()));

self.addEventListener("fetch", (e) => {
  const { request } = e;
  const url = new URL(request.url);
  const root = scope();
  if (request.method !== "GET" || url.origin !== root.origin || !url.pathname.startsWith(root.pathname)) return;
  const path = url.pathname.slice(root.pathname.length);
  if (request.mode === "navigate") {
    if (path === "" || path === "index.html") e.respondWith(page(request));
    return;
  }
  const v = url.searchParams.get("v");
  if (BUILD.files[path] || (v && v !== BUILD.v)) e.respondWith(file(request, path));
});

self.addEventListener("message", (e) => {
  if (e.data?.type === "version") e.source?.postMessage({ type: "version", v: BUILD.v });
  if (e.data?.type !== "keep" || !Array.isArray(e.data.paths)) return;
  const wanted = e.data.paths.filter((p) => Object.hasOwn(BUILD.files, p));
  e.waitUntil(Promise.all(wanted.map((p) => keep(p).catch(() => {}))).then(() => drop(e.data.v)));
});

// the only page open runs this build: the one before is in nobody's use, its room goes back
async function drop(v) {
  if (v !== BUILD.v) return;
  const open = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  if (open.filter((c) => c.url.startsWith(scope().href)).length !== 1) return;
  for (const name of await older()) await caches.delete(name);
}
