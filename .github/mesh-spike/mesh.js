// SPIKE (mesh-spike): what a host page does with the engine's collab.* commands. It stands in for
// the real thing (a Yrs document over groupsCraft's mesh); tabs talk over a BroadcastChannel.
//
// Every paragraph (block) has versions, each naming the versions it was made from, as commits do.
// A block with one newest version is agreed. Two people changing it at once leave two newest
// versions: it has diverged, each of them goes on seeing their own, and nothing is lost. A
// version made from all the newest ones, adopted by a vote, brings it back to one.
// `first`: this tab starts the document; otherwise it is given it (the room says which, in the real thing).
window.startMesh = (site, first, channelName = 'mesh-spike') => {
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

  const add = (v) => {
    if (versions.has(v.vid)) return false;
    versions.set(v.vid, v);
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
      const v = { vid: `${site}:${++count}`, id: op.id, site, bases: before ? [before] : heads(op.id).map((h) => h.vid), pos, block: op.op === 'delete' ? null : op.block };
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
  const tally = async (pid) => {
    const p = proposals.get(pid);
    if (!p || p.done) return;
    const yes = Object.values(p.votes).filter(Boolean).length;
    if (yes * 2 <= members().length) return;
    p.done = true;
    // The same version whoever counts the votes, so several tabs adopting it is one adoption.
    const v = { vid: `~${pid}`, id: p.id, site: '~', bases: p.heads, pos: versions.get(p.heads[0]).pos, block: p.block };
    if (add(v)) post({ versions: [v] });
    await sync();
    await show(new Set([p.id]));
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
    else if (data.proposal) proposals.set(data.proposal.pid, data.proposal);
    else if (data.vote) next(async () => { const p = proposals.get(data.vote.pid); if (p) { p.votes[data.vote.site] = data.vote.yes; await tally(p.pid); } });
    else if (data.ask) answer(data.ask).then((yes) => post({ to: data.from, answer: { aid: data.ask.aid, yes } }));
    else if (data.answer) asks.get(data.answer.aid)?.(data.from, data.answer.yes);
  };

  const ready = first
    ? next(async () => { joined = true; await sync(); })
    : (post({ hello: true }), whenGiven);
  let waiting = false;
  const tick = () => { if (waiting || !joined) return; waiting = true; next(async () => { waiting = false; await sync(); }); };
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
    /** Puts one version to the group for a diverged block: `text` in this tab's own version of it (what an AI reviewer would hand over). */
    propose: (id, text) => next(async () => {
      await sync();
      const mine = versions.get(shown.get(id));
      const block = { ...mine.block, text, runs: [{ ...(mine.block.runs?.[0] ?? {}), len: new TextEncoder().encode(text).length }] };
      const p = { pid: `${site}-${++count}`, id, heads: heads(id).map((v) => v.vid), block, by: site, votes: { [site]: true } };
      proposals.set(p.pid, p);
      post({ proposal: p });
      await tally(p.pid);
      return p.pid;
    }),
    proposals: () => [...proposals.values()].map((p) => ({ pid: p.pid, id: p.id, by: p.by, text: p.block.text, votes: p.votes, done: p.done === true })),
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
