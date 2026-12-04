// SPIKE (mesh-spike): a reviewer as a member that holds no document, standing in for the AI member
// groups-agent would be. It hears a review request, hands it to `window.__reviewer` (the test's
// scripted answers, or a model), and puts what comes back to the group as proposals. It has no
// vote: the people do.
window.startReviewer = (channelName) => {
  const channel = new BroadcastChannel(channelName);
  window.__heard = [];
  let n = 0;
  channel.onmessage = async ({ data }) => {
    if (!data.review) return;
    window.__heard.push(data.review);
    const answer = await window.__reviewer(data.review);
    for (const p of answer.proposals ?? []) {
      const items = p.items.map((i) => { const asked = data.review.items.find((x) => x.id === i.id); return { id: i.id, base: asked.base, heads: asked.heads, text: i.text }; });
      channel.postMessage({ from: 'reviewer', proposal: { pid: `reviewer-${data.review.rid}-${++n}`, by: 'reviewer', note: p.note ?? '', items, votes: {} } });
    }
  };
};
