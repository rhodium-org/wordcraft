// SPIKE (mesh-spike): two tabs of the built web app in one headless Chrome, each with mesh.js,
// editing one document over a BroadcastChannel.
//   MODULES=<a package.json beside a node_modules with puppeteer-core> node spike.mjs <dist/web> <out dir> [chrome]
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { mkdir, readFile, stat, writeFile } from 'node:fs/promises';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const puppeteer = createRequire(process.env.MODULES ?? import.meta.url)('puppeteer-core');
const [SITE, OUT, CHROME = '/usr/bin/google-chrome'] = process.argv.slice(2);
const HERE = dirname(fileURLToPath(import.meta.url));
await mkdir(OUT, { recursive: true });

const index = await readFile(join(SITE, 'index.html'), 'utf8');
if (!index.includes('<canvas id="wordcraft_canvas"></canvas>')) throw new Error('index.html has no plain wordcraft_canvas to host');
const READY = `<script>{ const c = document.getElementById('wordcraft_canvas'); c.addEventListener('wordcraft:ready', () => { window.__ready = true; }); }</script>`;
const host = index.replace('<canvas id="wordcraft_canvas"></canvas>', '<canvas id="wordcraft_canvas" data-host="page"></canvas>').replace('</body>', `${READY}<script>${await readFile(join(HERE, 'mesh.js'), 'utf8')}</script></body>`);
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.css': 'text/css' };
const server = createServer(async (req, res) => {
  const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  if (path === '/host.html') return void res.writeHead(200, { 'Content-Type': 'text/html' }).end(host);
  const file = normalize(join(SITE, path));
  try { await stat(file); res.writeHead(200, { 'Content-Type': TYPES[extname(file)] ?? 'application/octet-stream' }).end(await readFile(file)); }
  catch { res.writeHead(404).end(); }
});
await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, protocolTimeout: 600_000,
  args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist', '--no-sandbox',
    '--disable-renderer-backgrounding', '--disable-background-timer-throttling', '--disable-backgrounding-occluded-windows'] });

const results = [];
let failed = false;
const check = (name, ok, evidence) => {
  results.push({ name, ok, evidence });
  if (!ok) failed = true;
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}\n      ${JSON.stringify(evidence)}`);
};
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

async function tab(site, first, template = 'blank', channel = 'mesh-spike') {
  const page = await browser.newPage();
  await page.setViewport({ width: 1100, height: 800 });
  page.on('pageerror', (e) => console.log(`[${site}] page error: ${e.message}`));
  await page.goto(`http://127.0.0.1:${server.address().port}/host.html`);
  await page.waitForFunction(() => window.__ready === true && typeof window.wordcraft === 'object', { timeout: 300_000 });
  await page.evaluate(async (template) => { await window.wordcraft.execute('file.new', { template }); await window.wordcraft.execute('ui.backstage', { value: false }); }, template);
  await page.evaluate(async (site, first, channel) => { window.mesh = window.startMesh(site, first, channel); await window.mesh.ready; }, site, first, channel);
  return page;
}
const run = (page, id, params = {}) => page.evaluate((id, params) => window.wordcraft.execute(id, params), id, params);
/** The body's paragraphs and the caret, as the app itself reports them. */
const look = (page) => page.evaluate(async () => {
  const d = await window.wordcraft.docInspect({ text: true });
  return { texts: (d.blocks ?? d.body ?? []).map((b) => b.text ?? ''), selection: d.selection, canUndo: d.canUndo, raw: d.blocks || d.body ? undefined : Object.keys(d) };
});
const caret = (page, block, off) => run(page, 'caret.set', { pos: { story: 'body', path: [block], off } });
/** Waits until both tabs show the same paragraphs and `want` holds of them; returns them and how long it took. */
async function same(a, b, want = () => true, limit = 20_000) {
  const start = Date.now();
  let la, lb;
  while (Date.now() - start < limit) {
    [la, lb] = await Promise.all([look(a), look(b)]);
    if (JSON.stringify(la.texts) === JSON.stringify(lb.texts) && want(la.texts)) return { ok: true, ms: Date.now() - start, a: la, b: lb };
    await sleep(50);
  }
  return { ok: false, ms: Date.now() - start, a: la, b: lb };
}

try {
  const a = await tab('a', true);
  await run(a, 'text.insert', { text: 'Alpha' });
  await run(a, 'text.newParagraph');
  await run(a, 'text.insert', { text: 'Beta' });
  const b = await tab('b', false);
  let r = await same(a, b, (t) => t.join('|') === 'Alpha|Beta');
  check('a tab that joins gets the document', r.ok, { ms: r.ms, a: r.a?.texts, b: r.b?.texts, raw: r.a?.raw });
  check('joining is not a step the joiner can undo', r.b?.canUndo === false, { canUndo: r.b?.canUndo });

  // Both type at once, a character at a time, each in a paragraph of their own.
  await caret(a, 0, 5);
  await caret(b, 1, 4);
  const wordsA = ' typed by A at the same time', wordsB = ' typed by B at the same time';
  for (let i = 0; i < wordsA.length; i++) {
    await Promise.all([run(a, 'text.insert', { text: wordsA[i] }), run(b, 'text.insert', { text: wordsB[i] })]);
    if (i % 4 === 0) await sleep(60);
  }
  r = await same(a, b, (t) => t.join('|') === `Alpha${wordsA}|Beta${wordsB}`);
  check('typing at once in different paragraphs: both keep everything', r.ok, { ms: r.ms, a: r.a?.texts, b: r.b?.texts });
  check('each caret is still at the end of its own paragraph', r.a?.selection?.focus?.path?.[0] === 0 && r.a?.selection?.focus?.off === 5 + wordsA.length
    && r.b?.selection?.focus?.path?.[0] === 1 && r.b?.selection?.focus?.off === 4 + wordsB.length, { a: r.a?.selection, b: r.b?.selection });

  // How long one change takes to show in the other tab.
  const times = [];
  for (let i = 0; i < 5; i++) {
    const t0 = Date.now();
    await run(a, 'text.insert', { text: String(i) });
    const seen = await same(a, b, (t) => t[0].endsWith(String(i)), 10_000);
    times.push(seen.ok ? Date.now() - t0 : -1);
    await sleep(100);
  }
  check('a change shows in the other tab', times.every((t) => t >= 0), { ms: times });

  // B adds a paragraph above A's caret; A's caret stays in its paragraph and the real keyboard types there.
  await caret(b, 0, 0);
  await run(b, 'text.newParagraph');
  await caret(b, 0, 0);
  await run(b, 'text.insert', { text: 'Top, from B' });
  r = await same(a, b, (t) => t[0] === 'Top, from B' && t.length === 3);
  check('a paragraph added above moves the other caret down with its paragraph', r.ok && r.a?.selection?.focus?.path?.[0] === 1, { ms: r.ms, texts: r.a?.texts, a: r.a?.selection });
  await a.bringToFront();
  await a.focus('#wordcraft_canvas');
  await a.keyboard.type('!!', { delay: 40 });
  r = await same(a, b, (t) => t[1].endsWith('!!') && t[1].startsWith('Alpha'));
  check('keys typed on the keyboard land in that paragraph and reach the other tab', r.ok, { ms: r.ms, a: r.a?.texts, b: r.b?.texts });

  // A undoes: A's own typing goes, B's paragraph stays.
  const before = r.a?.texts;
  await run(a, 'edit.undo');
  r = await same(a, b, (t) => t[0] === 'Top, from B' && t.length === 3 && !t[1].endsWith('!!'));
  check("Undo takes back this person's typing and leaves the other's paragraph", r.ok, { ms: r.ms, before, after: r.a?.texts, b: r.b?.texts });

  // Both change the same paragraph at once: one version is kept, the same one in both tabs.
  await caret(a, 2, 0);
  await caret(b, 2, 0);
  await Promise.all([run(a, 'text.insert', { text: '[A] ' }), run(b, 'text.insert', { text: '[B] ' })]);
  await sleep(1500);
  r = await same(a, b);
  const last = r.a?.texts?.[2] ?? '';
  const sum = (s) => { const mid = (v) => [...v].sort((x, y) => x - y)[v.length >> 1]; return { ...s, pullMs: { n: s.pullMs.length, median: mid(s.pullMs), max: Math.max(...s.pullMs) }, applyMs: { n: s.applyMs.length, median: mid(s.applyMs), max: Math.max(...s.applyMs) }, transitMs: { median: mid(s.transitMs), max: Math.max(...s.transitMs) } }; };
  const stats = { a: sum(await a.evaluate(() => window.mesh.stats)), b: sum(await b.evaluate(() => window.mesh.stats)) };
  console.log('visible:', await a.evaluate(() => document.visibilityState), await b.evaluate(() => document.visibilityState));
  check('the same paragraph changed by both at once: the tabs agree', r.ok, { kept: last, bothKept: last.includes('[A]') && last.includes('[B]') });
  check('the order the host holds is the order in each document, and nothing went wrong', stats.a.misordered + stats.b.misordered === 0 && stats.a.errors.length + stats.b.errors.length === 0, stats);
  const orders = await Promise.all([a, b].map((p) => p.evaluate(async () => ({ host: window.mesh.order(), engine: (await window.wordcraft.execute('collab.pull', {})).order }))));
  check('block ids agree between the tabs and with the engine', JSON.stringify(orders[0].host) === JSON.stringify(orders[1].host) && orders.every((o) => JSON.stringify(o.host) === JSON.stringify(o.engine)), orders);
  await a.screenshot({ path: join(OUT, 'tab-a.png') });

  // A document with more than plain paragraphs: the sample, with headings, lists, a table, a quote and a header.
  const c = await tab('c', true, 'sample', 'mesh-sample');
  const d = await tab('d', false, 'blank', 'mesh-sample');
  const whole = (page) => page.evaluate(async () => { const x = await window.wordcraft.docInspect({ text: true }); return { blocks: x.blocks, parts: x.parts, pages: x.pages, words: x.words, sections: x.sections }; });
  let wc, wd;
  for (let i = 0; i < 100; i++) { [wc, wd] = await Promise.all([whole(c), whole(d)]); if (wc.blocks.length === wd.blocks.length) break; await sleep(200); }
  const differing = wc.blocks.map((x, i) => (JSON.stringify(x) === JSON.stringify(wd.blocks[i]) ? null : i)).filter((i) => i !== null);
  check('a joiner of the sample document has the same body blocks, styles and lists by name', differing.length === 0 && wc.blocks.length === wd.blocks.length, { blocks: [wc.blocks.length, wd.blocks.length], differing: differing.slice(0, 10), first: differing.length ? [wc.blocks[differing[0]], wd.blocks[differing[0]]] : undefined });
  check('and the same pages, headers and footers, and sections', wc.pages === wd.pages && JSON.stringify(wc.parts) === JSON.stringify(wd.parts) && JSON.stringify(wc.sections) === JSON.stringify(wd.sections), { pages: [wc.pages, wd.pages], parts: [wc.parts.length, wd.parts.length], partsC: wc.parts.map((p) => p.kind), partsD: wd.parts.map((p) => p.kind) });
  await c.bringToFront();
  await c.screenshot({ path: join(OUT, 'sample-owner.png') });
  await d.bringToFront();
  await d.screenshot({ path: join(OUT, 'sample-joiner.png') });
  await b.screenshot({ path: join(OUT, 'tab-b.png') });
} catch (error) {
  check('the run finished', false, { error: String(error?.stack ?? error) });
} finally {
  await writeFile(join(OUT, 'results.json'), JSON.stringify(results, null, 2));
  await browser.close();
  server.close();
}
process.exit(failed ? 1 : 0);
