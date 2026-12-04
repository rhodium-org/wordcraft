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
  if (path === '/reviewer.html') return void res.writeHead(200, { 'Content-Type': 'text/html' }).end(`<!doctype html><script>${await readFile(join(HERE, 'reviewer.js'), 'utf8')}</script>`);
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
  await page.evaluateOnNewDocument(() => { window.__meshIdle = 1500; });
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

  // Where the other person is, by paragraph, as each tab knows it.
  await caret(b, 2, 4);
  await sleep(600);
  const whereB = (await a.evaluate(() => window.mesh.people())).find((p) => p.who === 'b');
  const selB = (await look(b)).selection.focus;
  check("each tab knows which paragraph the other person's caret is in", whereB?.block === selB.path[0] && whereB?.off === selB.off, { asAKnows: whereB, asBHas: selB });

  // Both change the same paragraph at once: it diverges, each keeps their own words, nothing is lost.
  await caret(a, 2, 0);
  await caret(b, 2, 0);
  await Promise.all([run(a, 'text.insert', { text: '[A] ' }), run(b, 'text.insert', { text: '[B] ' })]);
  await sleep(1500);
  let [la, lb] = await Promise.all([look(a), look(b)]);
  let [da, db] = await Promise.all([a, b].map((p) => p.evaluate(() => window.mesh.diverged())));
  check('the same paragraph changed by both at once: each keeps their own words', la.texts[2].startsWith('[A] Beta') && lb.texts[2].startsWith('[B] Beta'), { a: la.texts[2], b: lb.texts[2] });
  check("and both tabs hold both versions, marked as diverged", da.length === 1 && JSON.stringify(da) === JSON.stringify(db) && da[0].versions.length === 2, { a: da, b: db });
  // Each goes on typing in their own version while it is diverged.
  await run(a, 'text.insert', { text: 'more ' });
  await sleep(800);
  [la, lb] = await Promise.all([look(a), look(b)]);
  da = await b.evaluate(() => window.mesh.diverged());
  check('typing on while diverged stays in that person\'s version, and the other tab is told of it', la.texts[2].startsWith('[A] more Beta') && lb.texts[2].startsWith('[B] Beta') && da[0]?.versions.some((v) => v.text.startsWith('[A] more Beta')), { a: la.texts[2], b: lb.texts[2], bKnows: da[0]?.versions.map((v) => v.text) });

  // A unified version is put to the group (the words an AI reviewer would hand over) and voted in.
  const unified = `[A] more [B] ${la.texts[2].slice('[A] more '.length)}`;
  const pid = await a.evaluate((id, text) => window.mesh.propose(id, text), da[0].id, unified);
  await sleep(600);
  [la, lb] = await Promise.all([look(a), look(b)]);
  const waitingOn = await b.evaluate(() => window.mesh.proposals());
  check('one vote of two does not adopt it', la.texts[2].startsWith('[A] more Beta') && lb.texts[2].startsWith('[B] Beta') && waitingOn[0]?.done === false, { proposals: waitingOn });
  await b.evaluate((pid) => window.mesh.vote(pid, true), pid);
  r = await same(a, b, (t) => t[2] === unified);
  da = await a.evaluate(() => window.mesh.diverged());
  check('a majority adopts it: both tabs show the unified paragraph and nothing is diverged', r.ok && da.length === 0, { ms: r.ms, a: r.a?.texts[2], b: r.b?.texts[2], diverged: da });

  // Undo across someone else's change: they are asked, and it happens only if they agree.
  await caret(a, 1, 0);
  await run(a, 'text.insert', { text: 'A-first ' });
  r = await same(a, b, (t) => t[1].startsWith('A-first '));
  await caret(b, 1, 0);
  await run(b, 'text.insert', { text: 'B-then ' });
  r = await same(a, b, (t) => t[1].startsWith('B-then A-first '));
  check('one after the other in a paragraph is no divergence', r.ok && (await a.evaluate(() => window.mesh.diverged())).length === 0, { a: r.a?.texts[1] });
  await b.evaluate(() => { window.__asked = []; window.mesh.onAsk(async (ask) => { window.__asked.push(ask); return false; }); });
  let undone = await a.evaluate(() => window.mesh.undo());
  await sleep(500);
  r = await same(a, b, (t) => t[1].startsWith('B-then A-first '));
  check('Undo of typing someone has since changed asks them; refused, nothing changes', undone.done === false && r.ok, { undone, asked: await b.evaluate(() => window.__asked) });
  // The same Undo from the keyboard, past the relay: the engine itself refuses it.
  await a.bringToFront();
  await a.focus('#wordcraft_canvas');
  await a.keyboard.down('Control'); await a.keyboard.press('z'); await a.keyboard.up('Control');
  await sleep(800);
  r = await same(a, b, (t) => t[1].startsWith('B-then A-first '));
  check('Ctrl+Z on the keyboard is refused too', r.ok, { a: r.a?.texts[1], b: r.b?.texts[1] });
  await b.evaluate(() => window.mesh.onAsk(async () => true));
  undone = await a.evaluate(() => window.mesh.undo());
  r = await same(a, b, (t) => !t[1].includes('A-first') && !t[1].includes('B-then'));
  check('agreed, the Undo takes back both, in both tabs', undone.done === true && r.ok, { undone, a: r.a?.texts[1], b: r.b?.texts[1] });

  const sum = (s) => { const mid = (v) => [...v].sort((x, y) => x - y)[v.length >> 1]; return { ...s, pullMs: { n: s.pullMs.length, median: mid(s.pullMs), max: Math.max(...s.pullMs) }, applyMs: { n: s.applyMs.length, median: mid(s.applyMs), max: Math.max(...s.applyMs) } }; };
  const stats = { a: sum(await a.evaluate(() => window.mesh.stats)), b: sum(await b.evaluate(() => window.mesh.stats)) };
  check('nothing went wrong in either relay', stats.a.errors.length + stats.b.errors.length === 0, stats);
  const orders = await Promise.all([a, b].map((p) => p.evaluate(async () => ({ host: window.mesh.order(), engine: (await window.wordcraft.execute('collab.pull', {})).order }))));
  check('block ids agree between the tabs and with the engine', JSON.stringify(orders[0].host) === JSON.stringify(orders[1].host) && orders.every((o) => JSON.stringify(o.host) === JSON.stringify(o.engine)), orders);
  await a.screenshot({ path: join(OUT, 'tab-a.png') });

  // A document with more than plain paragraphs: the sample, with headings, lists, a table, a quote and a header.
  const c = await tab('c', true, 'sample', 'mesh-sample');
  const d = await tab('d', false, 'blank', 'mesh-sample');
  const whole = (page) => page.evaluate(async () => { const x = await window.wordcraft.docInspect({ text: true }); return { blocks: x.blocks, parts: x.parts, pages: x.pages, words: x.words, sections: x.sections }; });
  let wc, wd;
  [wc, wd] = await Promise.all([whole(c), whole(d)]);
  const differing = wc.blocks.map((x, i) => (JSON.stringify(x) === JSON.stringify(wd.blocks[i]) ? null : i)).filter((i) => i !== null);
  check('a joiner of the sample document has the same body blocks', differing.length === 0 && wc.blocks.length === wd.blocks.length, { blocks: [wc.blocks.length, wd.blocks.length], differing: differing.slice(0, 10), first: differing.length ? [wc.blocks[differing[0]], wd.blocks[differing[0]]] : undefined });
  check('and the same pages, headers and footers, and sections', wc.pages === wd.pages && JSON.stringify(wc.parts) === JSON.stringify(wd.parts) && JSON.stringify(wc.sections) === JSON.stringify(wd.sections), { pages: [wc.pages, wd.pages], parts: [wc.parts.length, wd.parts.length], partsC: wc.parts.map((p) => p.kind), partsD: wd.parts.map((p) => p.kind) });
  // After the join the owner edits the header: document-level changes are not carried yet.
  const header = wc.parts.find((p) => p.kind === 'header');
  await run(c, 'caret.set', { pos: { story: { part: header.id }, path: [0], off: 0 } });
  await run(c, 'text.insert', { text: 'EDITED ' });
  await sleep(1500);
  [wc, wd] = await Promise.all([whole(c), whole(d)]);
  const hc = wc.parts.find((p) => p.kind === 'header')?.text, hd = wd.parts.find((p) => p.kind === 'header')?.text;
  check('KNOWN GAP: a header edited after the join does not reach the joiner', hc?.startsWith('EDITED') && hc !== hd, { owner: hc, joiner: hd });

  // Three people: one joins while a paragraph is diverged, and a vote of two to one adopts a version.
  const e = await tab('e', true, 'blank', 'mesh-vote');
  await run(e, 'text.insert', { text: 'Para' });
  const f = await tab('f', false, 'blank', 'mesh-vote');
  await same(e, f, (t) => t[0] === 'Para');
  await caret(e, 0, 4);
  await caret(f, 0, 4);
  await Promise.all([run(e, 'text.insert', { text: ' from E' }), run(f, 'text.insert', { text: ' from F' })]);
  await sleep(1200);
  const g = await tab('g', false, 'blank', 'mesh-vote');
  await sleep(2600);
  const lg = await look(g);
  let dg = await g.evaluate(() => window.mesh.diverged());
  check('a third person joining while it is diverged is shown one version and told of both', lg.texts[0] === 'Para from E' && dg.length === 1 && dg[0].versions.length === 2, { shown: lg.texts, told: dg });
  const all3 = 'Para from E and F';
  const pid3 = await e.evaluate((id, text) => window.mesh.propose(id, text), dg[0].id, all3);
  await f.evaluate((pid) => window.mesh.vote(pid, false), pid3);
  await sleep(800);
  let three = await Promise.all([e, f, g].map(look));
  check('one for and one against, of three: not adopted', three[0].texts[0] === 'Para from E' && three[1].texts[0] === 'Para from F', { texts: three.map((x) => x.texts[0]), proposals: await g.evaluate(() => window.mesh.proposals()) });
  await g.evaluate((pid) => window.mesh.vote(pid, true), pid3);
  for (let i = 0; i < 100; i++) { three = await Promise.all([e, f, g].map(look)); if (three.every((x) => x.texts[0] === all3)) break; await sleep(100); }
  const left = await Promise.all([e, f, g].map((p) => p.evaluate(() => window.mesh.diverged().length)));
  check('two to one adopts it for all three, the one who voted against included', three.every((x) => x.texts[0] === all3) && left.every((n) => n === 0), { texts: three.map((x) => x.texts[0]), diverged: left });

  // A reviewer: two people change two paragraphs that depend on each other, in different places.
  const h = await tab('h', true, 'blank', 'mesh-review');
  await run(h, 'text.insert', { text: 'The plan is approved.' });
  await run(h, 'text.newParagraph');
  await run(h, 'text.insert', { text: 'Nothing here changes.' });
  await run(h, 'text.newParagraph');
  await run(h, 'text.insert', { text: 'We start on Monday.' });
  await run(h, 'select.range', { anchor: { story: 'body', path: [0], off: 9 }, focus: { story: 'body', path: [0], off: 11 } });
  await run(h, 'format.bold');
  const i = await tab('i', false, 'blank', 'mesh-review');
  await same(h, i, (t) => t.length === 3 && t[2] === 'We start on Monday.');
  const reviewer = await browser.newPage();
  await reviewer.exposeFunction('__reviewer', (request) => {
    // What a model would be asked to do: here, scripted. Both paragraphs come back as one
    // proposal because they depend on each other; the first keeps the draft, the second does
    // not, since "They start on Tuesday" would contradict the first paragraph's "we".
    if (request.items.length === 1) return { proposals: [{ note: 'They disagree on how much; the paragraph before does not settle it.', items: [{ id: request.items[0].id, text: 'Something here changes.' }] }] };
    const [first, last] = request.items;
    return { proposals: [{ note: 'The two paragraphs belong together: the second follows the first in who is speaking.', items: [{ id: first.id, text: first.draft }, { id: last.id, text: 'We start on Tuesday, once the board has signed.' }] }] };
  });
  await reviewer.goto(`http://127.0.0.1:${server.address().port}/reviewer.html`);
  await reviewer.evaluate(() => window.startReviewer('mesh-review'));
  const swap = (page, block, from, to, text) => run(page, 'select.range', { anchor: { story: 'body', path: [block], off: from }, focus: { story: 'body', path: [block], off: to } }).then(() => run(page, 'text.insert', { text }));
  await Promise.all([swap(h, 0, 4, 8, 'proposal'), swap(i, 0, 20, 20, ' by the board')]);
  await Promise.all([swap(h, 2, 12, 18, 'Tuesday'), swap(i, 2, 0, 2, 'They')]);
  let heard = [];
  for (let n = 0; n < 100 && !heard.length; n++) { await sleep(200); heard = await reviewer.evaluate(() => window.__heard); }
  await sleep(800);
  const req = heard[0];
  check('when editing stops the reviewer is asked once, about both paragraphs together', heard.length === 1 && req?.items.length === 2, { asked: heard.length, items: req?.items.map((x) => ({ was: x.was, versions: x.versions, draft: x.draft })) });
  check('with a draft of each where different parts changed, the paragraphs around, and marked as a draft only', req?.items[0].draft === 'The proposal is approved by the board.' && req?.items[1].draft === 'They start on Tuesday.' && req?.context.some((c) => c.text === 'Nothing here changes.' && !c.diverged), { context: req?.context });
  let [lh, li] = await Promise.all([look(h), look(i)]);
  const put = await h.evaluate(() => window.mesh.proposals());
  check('the draft is not adopted, and the reviewer\'s proposal waits for a vote', lh.texts[0] === 'The proposal is approved.' && li.texts[0] === 'The plan is approved by the board.' && put.length === 1 && put[0].by === 'reviewer' && put[0].items.length === 2 && !put[0].done, { h: lh.texts, i: li.texts, proposals: put });
  await h.evaluate((pid) => window.mesh.vote(pid, true), put[0].pid);
  await sleep(600);
  [lh, li] = await Promise.all([look(h), look(i)]);
  check('one vote of two adopts neither paragraph', lh.texts[2] === 'We start on Tuesday.' && li.texts[2] === 'They start on Monday.', { h: lh.texts, i: li.texts });
  await i.evaluate((pid) => window.mesh.vote(pid, true), put[0].pid);
  r = await same(h, i, (t) => t[0] === 'The proposal is approved by the board.' && t[2] === 'We start on Tuesday, once the board has signed.');
  const bold = await i.evaluate(async () => { const d = await window.wordcraft.docInspect({ text: true }); const b = d.blocks[0]; return (b.runs ?? []).filter((x) => x.props?.bold).map((x) => b.text.slice(x.start, x.end)); });
  check('both vote: both paragraphs are adopted together in both tabs, and the bold word is still bold', r.ok && JSON.stringify(bold) === JSON.stringify(['is']) && (await h.evaluate(() => window.mesh.diverged().length)) === 0, { h: r.a?.texts, i: r.b?.texts, bold });
  // Both change the same words: there is no draft, and the reviewer is still asked.
  await Promise.all([swap(h, 1, 0, 7, 'Little'), swap(i, 1, 0, 7, 'Much')]);
  for (let n = 0; n < 100 && heard.length < 2; n++) { await sleep(200); heard = await reviewer.evaluate(() => window.__heard); }
  check('the same words changed by both: the reviewer is asked with no draft', heard.length === 2 && heard[1].items.length === 1 && heard[1].items[0].draft === null, { items: heard[1]?.items.map((x) => ({ was: x.was, versions: x.versions, draft: x.draft })) });
  const relays = { h: (await h.evaluate(() => window.mesh.stats)).errors, i: (await i.evaluate(() => window.mesh.stats)).errors };
  check('nothing went wrong in these relays', relays.h.length + relays.i.length === 0, relays);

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
