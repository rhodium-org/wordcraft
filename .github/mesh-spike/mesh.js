// SPIKE (mesh-spike): what a host page does with collab.pull and collab.apply. It stands in for
// the real thing (a Yrs document over groupsCraft's mesh): every block is one entry
// {id, pos, stamp, deleted, block}; the newest stamp wins a block, and blocks sit in the order of
// their pos, which never changes. Entries travel between tabs over a BroadcastChannel.
// `first`: this tab starts the document; otherwise it waits to be given it (the room says which, in the real thing).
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
  const entries = new Map();
  const channel = new BroadcastChannel(channelName);
  const stats = { sent: 0, received: 0, applied: 0, misordered: 0, lost: [], stale: [], errors: [], pullMs: [], applyMs: [], transitMs: [] };
  let clock = 0;
  let joined = false;
  let own = [];
  const newer = (a, b) => a[0] > b[0] || (a[0] === b[0] && a[1] > b[1]);
  const byPos = (a, b) => (a.pos < b.pos ? -1 : a.pos > b.pos ? 1 : a.id < b.id ? -1 : 1);
  const live = () => [...entries.values()].filter((e) => !e.deleted).sort(byPos);
  const run = (id, params) => window.wordcraft.execute(id, params);

  /** This person's changes since the last call, stamped and sent. */
  const sync = async () => {
    const t0 = performance.now();
    const pulled = await run('collab.pull', { site });
    stats.pullMs.push(Math.round(performance.now() - t0));
    const changed = [];
    for (const op of pulled.ops) {
      const stamp = [++clock, site];
      if (op.op === 'insert') {
        const at = pulled.order.indexOf(op.id);
        const before = at > 0 ? entries.get(pulled.order[at - 1]) : undefined;
        const after = pulled.order.slice(at + 1).map((id) => entries.get(id)).find((e) => e);
        let low = before ? before.pos : '';
        let high = after ? after.pos : null;
        if (high !== null && !(low < high)) { stats.misordered += 1; high = null; }
        entries.set(op.id, { id: op.id, pos: between(low, high), stamp, deleted: false, block: op.block });
      } else if (op.op === 'set') {
        const e = entries.get(op.id);
        if (!e) { stats.errors.push(`set of unknown ${op.id}`); continue; }
        entries.set(op.id, { ...e, stamp, base: e.stamp, deleted: false, block: op.block });
      } else {
        const e = entries.get(op.id);
        if (!e) continue;
        entries.set(op.id, { ...e, stamp, deleted: true });
      }
      changed.push(entries.get(op.id));
    }
    // Nothing is said until this tab knows whether it joined a document or started one.
    if (changed.length && joined) { stats.sent += changed.length; channel.postMessage({ from: site, at: Date.now(), entries: changed }); }
    return pulled;
  };

  /** Someone else's entries: the newer of each is kept, and what changed goes into the document. */
  const merge = async (incoming, whole) => {
    const pulled = await sync();
    let gone = [];
    if (whole && !joined) {
      // Joining a document that is already there: the blank paragraph this tab started with goes.
      joined = true;
      for (const id of own) entries.delete(id);
      gone = own;
      given();
    }
    const changed = new Set();
    for (const e of incoming) {
      clock = Math.max(clock, e.stamp[0]);
      const mine = entries.get(e.id);
      if (mine && e.base && !mine.deleted && !e.deleted && newer(mine.stamp, e.base) && mine.stamp[1] !== e.stamp[1]) stats.stale.push({ id: e.id, kept: newer(e.stamp, mine.stamp) ? 'theirs' : 'mine' });
      if (mine && !newer(e.stamp, mine.stamp)) continue;
      if (mine && mine.stamp[1] === site && !mine.deleted && !e.deleted && pulled.ops.some((o) => o.id === e.id)) stats.lost.push(e.id);
      entries.set(e.id, e);
      changed.add(e.id);
    }
    stats.received += incoming.length;
    if (!changed.size && !gone.length) return;
    const order = live();
    const ops = gone.map((id) => ({ op: 'delete', id }));
    for (const id of changed) if (entries.get(id)?.deleted) ops.push({ op: 'delete', id });
    order.forEach((e, i) => {
      if (changed.has(e.id)) ops.push({ op: 'insert', id: e.id, after: i > 0 ? order[i - 1].id : null, before: order[i + 1]?.id, block: e.block });
    });
    const t0 = performance.now();
    await run('collab.apply', { ops, order: order.map((e) => e.id) });
    stats.applyMs.push(Math.round(performance.now() - t0));
    stats.applied += ops.length;
  };

  const inbox = [];
  let queue = Promise.resolve();
  const next = (work) => { queue = queue.then(work).catch((e) => stats.errors.push(String(e))); return queue; };
  channel.onmessage = ({ data }) => {
    if (data.from === site) return;
    if (data.hello) next(async () => { await sync(); if (joined) channel.postMessage({ from: site, to: data.from, whole: true, entries: [...entries.values()] }); });
    else if (!data.to || data.to === site) {
      if (data.at) stats.transitMs.push(Date.now() - data.at);
      if (data.whole) return void next(() => merge(data.entries, true));
      inbox.push(...data.entries);
      if (inbox.length === data.entries.length) next(() => merge(inbox.splice(0), false));
    }
  };
  next(async () => {
    const mine = await sync();
    own = mine.order.slice();
    channel.postMessage({ from: site, hello: true });
  });
  let given;
  const whenGiven = new Promise((ok) => { given = ok; });
  const ready = first
    ? next(() => { joined = true; channel.postMessage({ from: site, at: Date.now(), entries: [...entries.values()] }); })
    : whenGiven;
  let waiting = false;
  const tick = () => { if (waiting) return; waiting = true; next(async () => { waiting = false; await sync(); }); };
  const timer = setInterval(tick, 100);
  return {
    ready,
    stats,
    settle: () => next(sync),
    order: () => live().map((e) => e.id),
    stop: () => { clearInterval(timer); channel.close(); },
  };
};
