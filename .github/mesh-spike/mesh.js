// SPIKE (mesh-spike): what a host page does with the engine's collab.* commands. It stands in for
// the real thing (a Yrs document over groupsCraft's mesh); tabs talk over a BroadcastChannel.
//
// Every paragraph (block) has versions, each naming the versions it was made from, as commits do.
// A block with one newest version is agreed. Two people changing it at once leave two newest
// versions: it has diverged, each of them goes on seeing their own, and nothing is lost. A
// version made from all the newest ones, adopted by a vote, brings it back to one.
// `first`: this tab starts the document; otherwise it is given it (the room says which, in the real thing).
window.startMesh = (site, first, channelName = 'mesh-spike') => {
  /** How long every diverged paragraph must be left alone before a reviewer is asked. */
  const IDLE = window.__meshIdle ?? 10_000;
  const D = '0123456789abcdefghijklmnopqrstuvwxyz';
  /** A key strictly between a and b (b null: no upper bound), with a random tail so two people's keys differ. */
  const between = (a, b) => {
    let out = '';
    for (let i = 0; ; i++) {
      const x = i < a.length ? D.indexOf(a[i]) : 0;
      const y = b !== null && i < b.length ? D.indexOf(b[i]) : 36;
      if (y - x > 1) { out += D[(x + y) >> 1]; break; }
      out += D[x];
      if (y - x === 1) b = null;
    }
    for (let i = 0; i < 3; i++) out += D[1 + Math.floor(Math.random() * 35)];
    return out;
  };
  const channel = new BroadcastChannel(channelName);
  const stats = { sent: 0, received: 0, applied: 0, errors: [], pullMs: [], applyMs: [] };
  const run = (id, params) => window.wordcraft.execute(id, params);
  const post = (message) => channel.postMessage({ from: site, ...message });

  /** vid → {vid, id, site, bases: [vid], pos, block | null (taken away)} */
  const versions = new Map();
  /** block id → [vid] */
  const of = new Map();
  /** block id → the vid this tab's document holds (absent or a taken-away version: not in the document) */
  const shown = new Map();
  let count = 0;
  let joined = false;

  /** block id → when a version of it last arrived here */
  const touched = new Map();
  const add = (v) => {
    if (versions.has(v.vid)) return false;
    versions.set(v.vid, v);
    touched.set(v.id, Date.now());
    of.set(v.id, [...(of.get(v.id) ?? []), v.vid]);
    return true;
  };
  /** The newest versions of a block: those no other version was made from. */
  const heads = (id) => {
    const all = (of.get(id) ?? []).map((vid) => versions.get(vid));
    const based = new Set(all.flatMap((v) => v.bases));
    return all.filter((v) => !based.has(v.vid)).sort((a, b) => (a.vid < b.vid ? -1 : 1));
  };
  /** Which version this tab shows: the only newest one; of several, this person's own, else the first by name. */
  const pick = (id) => { const h = heads(id); return h.find((v) => v.site === site) ?? h[0]; };
  const live = () => [...shown.entries()].map(([, vid]) => versions.get(vid)).filter((v) => v && v.block !== null).sort((a, b) => (a.pos < b.pos ? -1 : a.pos > b.pos ? 1 : a.id < b.id ? -1 : 1));
  const words = (v) => (v.block === null ? null : v.block.text ?? '(table)');

  /** Who is where: site → {id, off, at}. */
  const people = new Map();
  let caret = '';

  /** This person's changes since the last call become versions and are sent. */
  const sync = async () => {
    const t0 = performance.now();
    const pulled = await run('collab.pull', { site });
    stats.pullMs.push(Math.round(performance.now() - t0));
    const made = [];
    for (const op of pulled.ops) {
      const before = shown.get(op.id);
      let pos = before ? versions.get(before).pos : (of.get(op.id) ?? []).map((vid) => versions.get(vid).pos)[0];
      if (pos === undefined) {
        if (op.op !== 'insert') { stats.errors.push(`${op.op} of unknown ${op.id}`); continue; }
        const at = pulled.order.indexOf(op.id);
        const low = at > 0 ? versions.get(shown.get(pulled.order[at - 1]))?.pos ?? '' : '';
        let high = pulled.order.slice(at + 1).map((id) => versions.get(shown.get(id))?.pos).find((p) => p !== undefined) ?? null;
        if (high !== null && !(low < high)) { stats.errors.push(`order of ${op.id}`); high = null; }
        pos = between(low, high);
      }
      const v = { vid: `${site}:${++count}`, id: op.id, site, bases: before ? [before] : heads(op.id).map((h) => h.vid), pos, at: Date.now(), block: op.op === 'delete' ? null : op.block };
      add(v);
      shown.set(op.id, v.vid);
      made.push(v);
    }
    if (made.length && joined) { stats.sent += made.length; post({ versions: made }); }
    const now = pulled.caret ? `${pulled.caret.id}@${pulled.caret.off}` : '';
    if (now !== caret && joined) { caret = now; post({ presence: pulled.caret }); }
    people.set(site, { ...(pulled.caret ?? {}), at: Date.now() });
    return pulled;
  };

  /** Makes the document hold the version this tab should show of each of `ids`. */
  const show = async (ids) => {
    const changes = [];
    for (const id of ids) {
      const want = pick(id);
      if (!want || shown.get(id) === want.vid) continue;
      const had = versions.get(shown.get(id));
      shown.set(id, want.vid);
      if (want.block === null) { if (had && had.block !== null) changes.push({ op: 'delete', id }); } else changes.push({ op: 'insert', id, block: want.block });
    }
    if (!changes.length) return;
    const order = live().map((v) => v.id);
    const ops = [...changes.filter((c) => c.op === 'delete'), ...changes.filter((c) => c.op === 'insert').sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id))];
    const t0 = performance.now();
    await run('collab.apply', { ops, order });
    stats.applyMs.push(Math.round(performance.now() - t0));
    stats.applied += ops.length;
  };

  /** Someone else's versions: kept, and the document follows where it should. */
  const merge = async (incoming) => {
    await sync();
    const touched = new Set();
    for (const v of incoming) if (add(v)) touched.add(v.id);
    stats.received += incoming.length;
    await show(touched);
  };

  let given;
  const whenGiven = new Promise((ok) => { given = ok; });
  /** Joining: the whole document as someone holds it, its blocks under their ids, and every version. */
  const join = async (whole) => {
    if (joined) return;
    await run('collab.adopt', { site, document: whole.document, ids: whole.ids });
    for (const v of whole.versions) add(v);
    for (const [id, vid] of whole.shown) shown.set(id, vid);
    joined = true;
    await show(new Set(whole.shown.map(([id]) => id)));
    given();
  };

  // Resolving a diverged block as a group: a proposal, votes, and the version it becomes.
  /** pid → {pid, id, heads: [vid], block, by, votes: {site: bool}} */
  const proposals = new Map();
  const members = () => [...people.entries()].filter(([, p]) => Date.now() - p.at < 10_000).map(([s]) => s);
  /** Every version a version was made from, itself included. */
  const before = (vid, seen = new Set()) => { if (seen.has(vid) || !versions.has(vid)) return seen; seen.add(vid); for (const b of versions.get(vid).bases) before(b, seen); return seen; };
  /** The newest version every one of `hs` was made from. */
  const common = (hs) => {
    const sets = hs.map((h) => before(h.vid));
    let v = hs[0];
    for (const guard = new Set(); v && !guard.has(v.vid); v = versions.get(v.bases[0])) { guard.add(v.vid); if (sets.every((s) => s.has(v.vid)) && !hs.some((h) => h.vid === v.vid)) return v; }
    return undefined;
  };
  const tally = async (pid) => {
    const p = proposals.get(pid);
    if (!p || p.done) return;
    const yes = Object.values(p.votes).filter(Boolean).length;
    if (yes * 2 <= members().length) return;
    p.done = true;
    // The paragraphs of one proposal are adopted together or not at all. Each is the same
    // version whoever counts the votes: the reviewed words put into the paragraph the versions
    // were made from, by the engine, so formatting outside what changed is kept.
    const made = [];
    for (const item of p.items) {
      const from = versions.get(item.base);
      if (!from || from.block === null || from.block.kind !== 'para') { stats.errors.push(`proposal ${pid}: no paragraph to put the words into for ${item.id}`); return; }
      const { block } = await run('collab.retext', { block: from.block, text: item.text });
      made.push({ vid: `~${pid}/${item.id}`, id: item.id, site: '~', bases: item.heads, pos: from.pos, at: Date.now(), block });
    }
    const fresh = made.filter(add);
    if (fresh.length) post({ versions: fresh });
    await sync();
    await show(new Set(p.items.map((i) => i.id)));
  };

  // When every diverged paragraph has been left alone for a while, a reviewer is asked once
  // about all of them together, since changes in different paragraphs can depend on each other.
  // With each: what it was, each person's version, and a draft of them as one where they changed
  // different parts of it. The draft is characters put together and nothing more; whether it
  // holds up in meaning and tone is the reviewer's to judge, with the paragraphs around it and
  // what else each person changed.
  const asked = new Set();
  const reviews = [];
  const review = async () => {
    const ids = [...of.keys()].filter((id) => heads(id).length > 1);
    if (!ids.length || ids.some((id) => Date.now() - (touched.get(id) ?? 0) < IDLE)) return;
    const authors = [...new Set(ids.flatMap((id) => heads(id).map((h) => h.site)))].filter((s) => s !== '~').sort();
    if (authors[0] !== site) return;
    const key = ids.flatMap((id) => heads(id).map((h) => h.vid)).sort().join(' ');
    if (asked.has(key)) return;
    asked.add(key);
    const items = [];
    for (const id of ids) {
      const hs = heads(id);
      const base = common(hs);
      const paras = base && base.block?.kind === 'para' && hs.every((h) => h.block?.kind === 'para');
      const draft = paras ? await run('collab.merge', { base: base.block, versions: hs.map((h) => h.block) }) : { draft: null };
      items.push({ id, base: base?.vid, heads: hs.map((h) => h.vid), was: base ? words(base) : null, versions: hs.map((h) => ({ by: h.site, text: words(h) })), draft: draft.draft ? draft.text : null });
    }
    const since = Math.min(...ids.flatMap((id) => heads(id).map((h) => h.at ?? Date.now()))) - 60_000;
    const order = live();
    const request = {
      rid: `${site}-${++count}`,
      items,
      // The document in order; a diverged paragraph is given as it was before it diverged.
      context: order.map((v) => ({ id: v.id, diverged: ids.includes(v.id), text: ids.includes(v.id) ? items.find((i) => i.id === v.id).was : words(v) })),
      // What else each person changed lately, in paragraphs that have not diverged.
      recent: order.filter((v) => !ids.includes(v.id) && v.site !== '~' && (v.at ?? 0) >= since).map((v) => ({ by: v.site, id: v.id, text: words(v) })),
    };
    reviews.push(request);
    post({ review: request });
  };

  // Undo that would take back someone else's change: they are asked first.
  const asks = new Map();
  let answer = async () => true;

  const inbox = [];
  let queue = Promise.resolve();
  const next = (work) => { const done = queue.then(work); queue = done.catch((e) => stats.errors.push(String(e?.stack ?? e))); return done; };
  channel.onmessage = ({ data }) => {
    if (data.from === site || (data.to && data.to !== site)) return;
    if (data.hello) {
      next(async () => {
        if (!joined) return;
        const pulled = await run('collab.pull', { site, all: true });
        post({ to: data.from, whole: { document: pulled.document, ids: pulled.order, versions: [...versions.values()], shown: [...shown.entries()] } });
      });
    } else if (data.whole) next(() => join(data.whole));
    else if (data.versions) {
      inbox.push(...data.versions);
      if (inbox.length === data.versions.length) next(() => merge(inbox.splice(0)));
    } else if ('presence' in data) people.set(data.from, { ...(data.presence ?? {}), at: Date.now() });
    else if (data.review) reviews.push(data.review);
    else if (data.proposal) proposals.set(data.proposal.pid, data.proposal);
    else if (data.vote) next(async () => { const p = proposals.get(data.vote.pid); if (p) { p.votes[data.vote.site] = data.vote.yes; await tally(p.pid); } });
    else if (data.ask) answer(data.ask).then((yes) => post({ to: data.from, answer: { aid: data.ask.aid, yes } }));
    else if (data.answer) asks.get(data.answer.aid)?.(data.from, data.answer.yes);
  };

  const ready = first
    ? next(async () => { joined = true; await sync(); })
    : (post({ hello: true }), whenGiven);
  let waiting = false;
  const tick = () => { if (waiting || !joined) return; waiting = true; next(async () => { waiting = false; await sync(); await review(); }); };
  const timer = setInterval(tick, 100);
  const beat = setInterval(() => { if (joined) post({ presence: people.get(site) }); }, 2000);

  return {
    ready,
    stats,
    settle: () => next(sync),
    order: () => live().map((v) => v.id),
    /** The blocks that have diverged, with each person's words. */
    diverged: () => [...of.keys()].map((id) => ({ id, versions: heads(id).map((v) => ({ vid: v.vid, by: v.site, text: words(v) })) })).filter((d) => d.versions.length > 1),
    /** Where everyone is: the block, how far into it, and which block of this tab's document that is. */
    people: () => { const order = live().map((v) => v.id); return [...people.entries()].map(([who, p]) => ({ who, id: p.id, off: p.off, block: order.indexOf(p.id) })); },
    /** Puts words for a diverged paragraph to the group, as a person may; a reviewer's proposal has the same shape and may cover several paragraphs. */
    propose: (id, text) => next(async () => {
      await sync();
      const hs = heads(id);
      const p = { pid: `${site}-${++count}`, by: site, note: '', items: [{ id, base: common(hs)?.vid, heads: hs.map((v) => v.vid), text }], votes: { [site]: true } };
      proposals.set(p.pid, p);
      post({ proposal: p });
      await tally(p.pid);
      return p.pid;
    }),
    proposals: () => [...proposals.values()].map((p) => ({ pid: p.pid, by: p.by, note: p.note, items: p.items.map((i) => ({ id: i.id, text: i.text })), votes: p.votes, done: p.done === true })),
    /** What reviewers have been asked, as this tab saw it. */
    reviews: () => reviews,
    vote: (pid, yes) => next(async () => { const p = proposals.get(pid); p.votes[site] = yes; post({ vote: { pid, site, yes } }); await tally(pid); }),
    /** How this tab answers when asked to let its change be taken back by someone's Undo. */
    onAsk: (handler) => { answer = handler; },
    /** Undo; if it would take back other people's changes they are asked, and it happens only if all say yes. */
    undo: () => next(async () => {
      await sync();
      const impact = (await run('collab.undoImpact', {})).blocks;
      const whose = [...new Set(impact.map((id) => versions.get(shown.get(id)).site).filter((s) => s !== site))];
      // A version the group voted in is the group's: one person's Undo does not take it back.
      if (whose.includes('~')) return { done: false, asked: whose, refused: ['~'] };
      if (whose.length) {
        const aid = `${site}-${++count}`;
        const said = new Map();
        const all = new Promise((ok) => { asks.set(aid, (who, yes) => { said.set(who, yes); if (whose.every((w) => said.has(w))) ok(); }); setTimeout(ok, 30_000); });
        post({ ask: { aid, by: site, blocks: impact.map((id) => ({ id, text: words(versions.get(shown.get(id))) })) } });
        await all;
        asks.delete(aid);
        const refused = whose.filter((w) => said.get(w) !== true);
        if (refused.length) return { done: false, asked: whose, refused };
      }
      if (whose.length) await run('collab.grant', {});
      await run('edit.undo', {});
      await sync();
      return { done: true, asked: whose };
    }),
    stop: () => { clearInterval(timer); clearInterval(beat); channel.close(); },
  };
};
