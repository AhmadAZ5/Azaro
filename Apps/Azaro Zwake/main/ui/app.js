// The page only shows what Rust sends and sends back commands. Text from an AI is always textContent, never HTML
'use strict';
(() => {
const $ = (id) => document.getElementById(id);
const tell = (cmd, more) => window.ipc && window.ipc.postMessage(JSON.stringify({ cmd, ...more }));
const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
const S = { about: {}, chat: [], turn: null, asks: [], cards: [], desk: {}, timer: {}, files: { all: [], attached: [] } };
const now = () => Math.floor(Date.now() / 1000);
const two = (n) => String(n).padStart(2, '0');
const ymd = (d) => `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
const clock = (s) => `${two(Math.floor(s / 60))}:${two(s % 60)}`;
const many = (n, one, more) => `${n} ${n === 1 ? one : more || one + 's'}`;

function el(tag, props, ...kids) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props || {})) {
    if (value == null) continue;
    if (key.startsWith('on')) node.addEventListener(key.slice(2), value);
    else if (key in node && typeof value !== 'string') node[key] = value;
    else node.setAttribute(key, value);
  }
  node.append(...kids.filter((k) => k != null && k !== false));
  return node;
}

/** Keeps the nodes that did not change, so focus, selection and hover survive an update */
function sync(box, items, make, soft) {
  const old = new Map([...box.children].map((n) => [n.dataset.key, n]));
  const keys = new Set();
  items.forEach((item, at) => {
    const key = String(item.key);
    keys.add(key);
    const same = JSON.stringify(soft ? { ...item, heard: 0 } : item);
    let node = old.get(key);
    if (!node || node.same !== same) {
      const fresh = make(item);
      fresh.dataset.key = key;
      fresh.same = same;
      if (node) {
        const held = node.contains(document.activeElement) && document.activeElement.dataset.f;
        node.replaceWith(fresh);
        if (held) fresh.querySelector(`[data-f="${held}"]`)?.focus();
      }
      node = fresh;
    }
    if (soft) soft(node, item);
    if (box.children[at] !== node) box.insertBefore(node, box.children[at] || null);
  });
  for (const [key, node] of old) if (!keys.has(key)) node.remove();
}

/* time that moves by itself */
function ago(at) {
  const s = Math.max(0, now() - at);
  return s < 10 ? 'now' : s < 60 ? `${s} s ago` : s < 3600 ? `${Math.floor(s / 60)} min ago` : s < 86400 ? `${Math.floor(s / 3600)} h ago` : `${Math.floor(s / 86400)} d ago`;
}
function length(s) {
  return s < 60 ? `${s} s` : s < 3600 ? `${Math.floor(s / 60)} min` : `${Math.floor(s / 3600)} h ${two(Math.floor(s / 60) % 60)}`;
}
function moveTime() {
  for (const t of document.querySelectorAll('time[data-since]')) t.textContent = length(Math.max(0, now() - t.dataset.since));
  for (const t of document.querySelectorAll('time[data-heard]')) t.textContent = ago(t.dataset.heard);
  showWork();
}
setInterval(moveTime, 1000);

/* chat */
const waiting = new Map(); // messages shown before Rust knows them
let cid = 0;
const atEnd = () => $('log').scrollHeight - $('log').scrollTop - $('log').clientHeight < 90;
function toEnd() { $('log').scrollTop = $('log').scrollHeight; }

function bubble(m) {
  // a job's long report is one line until he opens it
  if (m.role === 'note' && m.from !== 'Zwake' && (m.text.length > 140 || m.text.includes('\n'))) {
    return el('details', { class: 'm note' }, el('summary', null, `${m.from}: ${m.text.split('\n')[0].slice(0, 100)}`), m.text);
  }
  if (m.role === 'note') return el('p', { class: 'm note' }, m.from === 'Zwake' ? m.text : `${m.from}: ${m.text}`);
  if (m.role === 'you') return el('div', { class: `m you${m.text.length > 1200 ? ' long' : ''}`, tabindex: m.text.length > 1200 ? '0' : null }, m.text);
  const copy = el('button', { class: 'quiet copy', onclick: async () => { await navigator.clipboard.writeText(m.text); copy.textContent = 'Copied'; setTimeout(() => { copy.textContent = 'Copy'; }, 1500); } }, 'Copy');
  return el('div', { class: 'zw' }, el('div', { class: 'm zwake' }, m.text), copy);
}
function showChat() {
  const stay = atEnd();
  const keyed = S.chat.map((m) => ({ ...m, key: m.id }));
  const talk = S.talk || 0;
  const fresh = keyed.filter((m) => m.id >= talk);
  sync($('old'), keyed.filter((m) => m.id < talk), bubble);
  const early = [...waiting].map(([n, text]) => ({ key: `w${n}`, role: 'you', text }));
  const live = S.turn && S.turn.text ? [{ key: 'live', role: 'zwake', text: S.turn.text }] : [];
  earlier();
  sync($('new'), [...fresh, ...live, ...early], bubble);
  $('start').hidden = $('new').childElementCount > 0 || !!S.turn;
  showWork();
  if (stay) toEnd();
  $('jump').hidden = atEnd();
}
function earlier() {
  const n = $('old').childElementCount;
  if (!n) $('old').hidden = true;
  $('early').hidden = !n;
  $('early').textContent = $('old').hidden ? `Earlier chat (${n})` : 'Hide earlier chat';
  $('fresh').hidden = !$('new').childElementCount;
}
function showWork() {
  const busy = !!S.turn || waiting.size > 0;
  $('work').hidden = !busy;
  $('stop').hidden = !S.turn;
  if (!busy) return;
  const t = S.turn || { since: now(), doing: '', queued: 0 };
  const took = now() - t.since;
  $('doing').textContent = (t.doing || (t.text ? 'Writing' : 'Thinking')) + (took > 4 ? `, ${length(took)}` : '') + (t.queued ? `. ${many(t.queued, 'message')} waiting` : '');
}
function sizeStart() {
  $('start').style.minHeight = `${$('log').clientHeight - 36}px`;
}
new ResizeObserver(() => { const stay = atEnd() || !$('start').hidden; sizeStart(); if (stay) toEnd(); }).observe($('log'));
$('log').addEventListener('scroll', () => { $('jump').hidden = atEnd(); }, { passive: true });
$('early').onclick = () => { $('old').hidden = !$('old').hidden; earlier(); };
$('fresh').onclick = () => { $('old').hidden = true; tell('new_chat'); };
$('jump').onclick = () => { toEnd(); $('say').focus(); };
const RESUME = `Help me resume my work.
1. Find where I stopped: read the newest entry of dropoff.md in my projects, plus today's plan, open tasks and due reminders. If a project is a git repo, check its branch and uncommitted changes.
2. Pick the project I most likely want to continue (the most recent entry, unless something is due sooner).
3. Tell me in short points: what was done, what is unfinished, and anything waiting for my go. Only say what you actually read, and say what you couldn't read.
4. Offer three next steps, a, b and c, recommended first, each one line with the files it touches.
Change nothing until I pick one.`;
$('resume').onclick = () => { submit(RESUME); say.focus(); };

const say = $('say');
function sizeBox() { say.style.height = '0'; say.style.height = `${say.scrollHeight}px`; $('send').disabled = !say.value.trim() && !S.files.attached.length; }
function submit(text) {
  if (!text.trim() && !S.files.attached.length) return;
  waiting.set(++cid, text.trim() || 'Look at these files');
  tell('send', { text: text.trim() || 'Look at these files', cid });
  showChat();
  toEnd();
}
$('box').addEventListener('submit', (e) => { e.preventDefault(); const text = say.value; say.value = ''; const here = HERE[text.trim().toLowerCase()]; if (here) here(); else submit(text); sizeBox(); say.focus(); });
$('box').addEventListener('mousedown', (e) => { if (e.target === $('box') || e.target.id === 'hint') { e.preventDefault(); say.focus(); } });
say.addEventListener('input', sizeBox);
/* typing / lists the commands */
const COMMANDS = [['/model', '[room agent model] who works where'], ['/add', 'room name [model]'], ['/remove', 'room agent'], ['/mute', 'room agent, again to undo'], ['/promote', 'room agent, the right hand'], ['/save', 'room, keep a copy'], ['/undo', 'room, back to the last copy'], ['/limiter', '[1 to 100 or off] your daily limit'], ['/limits', 'what is left'], ['/night', '[room what to do] queue it for the night'], ['/doctor', '[what is wrong] check Zwake and the laptop'], ['/task', 'what to do'], ['/remind', '[date] time, then what'], ['/cal', 'open the calendar'], ['/metrics', 'cost, tokens, time and builds'], ['/usage', 'memory, CPU, disks and apps'], ['/room', 'name folder'], ['/open', 'room, in Zwake Code'], ['/check', 'folder and question, agents read and report'], ['/timer', 'minutes, a focus timer'], ['/sync', 'read your calendars again'], ['/drop', 'path, save a file'], ['/copy', 'the last answer'], ['/settings', 'colours and calendars'], ['/stop', 'stop the answer'], ['/clear', 'empty this chat'], ['/help', 'list these']];
let chosen = 0;
const offered = () => (/^\/\S*$/.test(say.value) ? COMMANDS.filter(([c]) => c.startsWith(say.value.toLowerCase())) : []);
function showSlash() {
  const list = offered();
  chosen = Math.min(chosen, Math.max(0, list.length - 1));
  $('slash').hidden = !list.length;
  setTimeout(() => $('slash').querySelector('.on')?.scrollIntoView({ block: 'nearest' }));
  $('slash').replaceChildren(...list.map(([cmd, what], i) => el('button', { type: 'button', role: 'option', class: i === chosen ? 'on' : null, 'aria-selected': String(i === chosen), onclick: () => complete(cmd) }, el('b', null, cmd), el('span', null, what))));
}
function complete(cmd) { say.value = `${cmd} `; chosen = 0; showSlash(); say.focus(); }
say.addEventListener('input', () => { chosen = 0; showSlash(); });
say.addEventListener('keydown', (e) => {
  const list = offered();
  if (!list.length) return;
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (step) chosen = (chosen + step + list.length) % list.length;
  else if (e.key === 'Escape') { $('slash').hidden = true; e.stopPropagation(); return; }
  // a command typed in full is sent by Enter, anything shorter is completed first
  else if (!$('slash').hidden && (e.key === 'Tab' || (e.key === 'Enter' && list[chosen][0] !== say.value))) complete(list[chosen][0]);
  else return;
  e.preventDefault();
  e.stopImmediatePropagation();
  if (step) showSlash();
});
$('box').addEventListener('submit', () => { $('slash').hidden = true; });
// these three are about this window only, so Rust never sees them
const HERE = {
  '/cal': () => view('calendar'),
  '/metrics': () => view('metrics'),
  '/usage': () => view('usage'),
  '/settings': () => panel('settings'),
  '/copy': () => { const last = [...document.querySelectorAll('#new .m.zwake')].pop(); if (last) navigator.clipboard.writeText(last.textContent).then(() => toast('Copied')); },
};

say.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); $('box').requestSubmit(); } });
$('stop').onclick = () => { tell('stop'); say.focus(); };

/* a newer version was installed while this one was open */
let later = false;
function showUpdate() {
  const jobs = S.update;
  $('update').hidden = !jobs || later;
  if ($('update').hidden) return;
  const same = JSON.stringify(jobs);
  if ($('update').same === same) return;
  $('update').same = same;
  const go = el('button', { class: 'go big', onclick: () => { go.disabled = true; go.textContent = 'Updating'; tell('update'); } }, jobs.length ? 'Stop, dropoff and update' : 'Update now');
  $('update').replaceChildren(el('div', { class: 'ask', role: 'group', 'aria-label': 'Update' },
    el('header', null, el('h3', null, 'A new Zwake is installed')),
    el('p', { class: 'words' }, jobs.length ? `${jobs.join(', ')} still working. I write where each stands in its dropoff.md, stop, update, and offer them back with a Go button.` : 'Nothing is running, this takes a few seconds.'),
    el('footer', null, el('button', { class: 'quiet', onclick: () => { later = true; showUpdate(); } }, 'Later'), go)));
}
/* what waits on him: a card with its own buttons */
function showAsks() {
  const stay = atEnd();
  sync($('asks'), keyedAsks(S.asks), askCard);
  const top = S.asks[0];
  say.placeholder = !top ? 'Tell Zwake what you want done' : top.kind === 'question' ? `Answer ${top.who}, or press a button` : top.kind === 'plan' ? 'Say what to change, or press Go' : 'Tell Zwake what you want done';
  if (stay) toEnd();
}
const keyedAsks = (asks) => asks.map((a) => ({ ...a, key: a.kind + (a.id || '') }));
const typing = () => (shown === 'room' ? $('r-say') : say);
function askCard(a) {
    const button = (label, kind, run) => el('button', { class: kind, 'data-f': label, onclick: () => { run(); typing().focus(); } }, label);
    let title;
    let body;
    let buttons;
    if (a.kind === 'plan') {
      title = a.jobs.length === 1 ? 'Start this job?' : `Start these ${a.jobs.length} jobs?`;
      body = el('ol', { class: 'plan' }, ...a.jobs.map((j) => el('li', null, el('b', null, j.room), el('span', null, j.goal.replace(/^check: /, 'Look only: ')))));
      buttons = [button('No', 'quiet', () => tell('plan', { yes: false })), button('Change it', 'quiet', () => {}), button('Go', 'go big', () => tell('plan', { yes: true }))];
    } else if (a.kind === 'allow') {
      title = `${a.room === a.who ? a.who : `${a.room}, ${a.who.split('/').pop()}`} wants to use ${a.what}`;
      body = el('pre', null, a.details);
      buttons = [button('Deny', 'quiet', () => tell('gate', { id: a.id, yes: false })), a.more && button('Allow for this job', 'quiet', () => tell('allow_job', { id: a.id })), button('Allow once', 'go big', () => tell('gate', { id: a.id, yes: true }))];
    } else {
      // lines like "a) Go" become buttons that answer with the letter
      const options = [...a.what.matchAll(/^\s*([a-d])[).]\s+(.+)$/gm)];
      title = `${a.room} needs your call`;
      body = el('p', { class: 'words' }, a.what.replace(/^\s*[a-d][).]\s+.+$\n?/gm, '').trim());
      const answer = (text) => () => tell('answer', { id: a.id, text });
      buttons = [button('Skip', 'quiet', () => tell('gate', { id: a.id, yes: false })), ...options.map(([, letter, label], i) => button(label, i ? 'quiet' : 'go big', answer(letter))).reverse()];
    }
    return el('div', { class: 'ask', role: 'group', 'aria-label': title }, el('header', null, el('span', { class: 'mark need' }), el('h3', null, title)), body, el('footer', null, ...buttons.filter(Boolean)));
}

/* operations */
const STATE = { working: 'Working', waiting: 'Waiting', stopping: 'Stopping', stopped: 'Stopped', done: 'Done', gone: 'Not answering' };
const base = (path) => (path || '').split(/[\\/]/).filter(Boolean).pop() || '';
const cardTime = (c) => c.ended ? el('time', { 'data-heard': String(c.ended) }) : c.since ? el('time', { 'data-since': String(c.since) }) : c.heard ? el('time', { 'data-heard': String(c.heard) }) : null;
function cardButtons(c) {
  const b = (label, cmd) => el('button', { class: 'quiet', 'data-f': cmd, 'aria-label': `${label} ${c.name}`, onclick: () => tell(cmd, { id: c.id }) }, label);
  return [
    c.answer && el('button', { class: 'go', 'data-f': 'answer', onclick: () => view('chat') }, 'Answer'),
    c.go && b('Go', 'card_go'), c.open && b('Open', 'card_open'), c.clear && b('Remove', 'card_clear'), c.stop && b('Stop', 'card_stop'),
  ];
}
/* what a finished job can show for itself. Undo takes two clicks */
function proofBox(c) {
  const p = c.proof;
  const bits = [p.count ? many(p.count, 'file') : 'no files changed', p.turns && many(p.turns, 'turn'), p.tokens && `${p.tokens.toLocaleString('en-GB')} tokens`, p.cost != null && `$${p.cost.toFixed(2)}`].filter(Boolean);
  const undo = el('button', { class: 'quiet', onclick: () => {
    if (undo.sure) return tell('card_undo', { id: c.id });
    undo.sure = true;
    undo.textContent = `Click again to put ${many(p.count, 'file')} back`;
  } }, 'Undo');
  return el('div', { class: 'proof' },
    el('p', null, el('b', { class: `verdict ${p.verdict === 'PASS' ? 'pass' : p.verdict === 'STOPPED' ? 'off' : 'fail'}` }, p.verdict), ` ${bits.join(', ')}`),
    el('p', { class: 'say' }, `You asked: ${p.asked.split('\n')[0]}`),
    p.count > 0 && el('details', null, el('summary', null, 'What changed'), el('ul', null, ...p.files.map(([how, file]) => el('li', null, `${how}  ${file}`)), p.count > p.files.length && el('li', null, `and ${p.count - p.files.length} more`))),
    el('div', { class: 'btns' }, el('button', { class: 'go', onclick: () => whatNow(c) }, 'What now?'), p.shots && el('button', { class: 'quiet', onclick: () => tell('card_shots', { id: c.id }) }, 'Screenshots'), p.undo && undo, p.undone && el('em', null, 'Undone'), p.no_undo && el('em', null, `No undo: ${p.no_undo}`)));
}
/* the same jobs inside the chat: running ones, and ended ones until removed or half an hour old */
function showLive() {
  const list = S.cards.filter((c) => c.id.startsWith('job:') && (!c.ended || now() - c.ended < 1800));
  sync($('livejobs'), list.map((c) => ({ ...c, key: c.id })), (c) => el('div', { class: `job${c.proof ? ' proved' : ''}`, onclick: (e) => { if (!e.target.closest('button, summary, ul')) panel('card', c.id); } },
    el('span', { class: `mark ${c.needs ? 'need' : c.state}` }),
    el('p', null, el('b', null, `${c.name}: `), c.ended ? `${STATE[c.state]}. ${c.task.split('\n')[0]}` : `${c.doing}. ${c.task.split('\n')[0]}`),
    !c.ended && cardTime(c),
    el('button', { class: 'quiet', onclick: () => tell('card_folder', { id: c.id }) }, 'Open folder'),
    el('button', { class: 'quiet', onclick: () => panel('card', c.id) }, c.ended ? 'Result' : 'Watch'),
    el('button', { class: 'quiet', onclick: () => openRoom(c.name) }, 'Chat'),
    c.stop && el('button', { class: 'quiet', onclick: () => tell('card_stop', { id: c.id }) }, 'Stop'),
    c.clear && el('button', { class: 'quiet', onclick: () => tell('card_clear', { id: c.id }) }, 'Remove'),
    c.proof && proofBox(c)));
}
function showCards() {
  showLive();
  showRooms();
  const sessions = S.cards.filter((c) => !c.id.startsWith('job:'));
  sync($('cards'), sessions.map((c) => ({ ...c, key: c.id })), (c) => el('article', { class: 'card' },
    el('div', { class: 'top' },
      el('span', { class: `mark ${c.needs ? 'need' : c.state}` }),
      el('button', { class: 'name', 'data-f': 'name', onclick: () => panel('card', c.id) }, c.name),
      cardTime(c)),
    c.needs ? el('p', { class: 'doing need' }, `Needs you: ${c.needs}`) : el('p', { class: 'doing' }, c.note || c.doing || STATE[c.state]),
    el('div', { class: 'end' }, el('span', { class: 'where' }, [c.needs ? 'Needs you' : STATE[c.state], base(c.folder).toLowerCase() !== c.name.toLowerCase() && base(c.folder), c.foreman && `Foreman ${c.foreman}`].filter(Boolean).join(', ')), ...cardButtons(c)),
  ), (node, c) => { const t = node.querySelector('time[data-heard]'); if (t && !c.ended) t.dataset.heard = c.heard; });
  const need = S.cards.filter((c) => c.needs).length;
  const work = S.cards.filter((c) => c.state === 'working' || c.state === 'stopping').length;
  $('ops-sum').textContent = S.cards.length ? [work ? `${work} working` : 'Nothing working right now', need && `${need} ${need === 1 ? 'needs' : 'need'} you`].filter(Boolean).join(', ') : '';
  $('ops-empty').hidden = S.cards.length > 0 || (S.desk.room || []).length > 0;
  $('cards').hidden = !sessions.length;
  moveTime();
}

/* a chat for each room: its own messages, its questions, and buttons for what can be done now */
let inRoom = '';
const jobOf = (name) => {
  const jobs = S.cards.filter((c) => c.id.startsWith('job:') && c.name === name);
  return jobs.find((c) => !c.ended) || jobs.sort((a, b) => b.ended - a.ended)[0];
};
const asksOf = (name) => S.asks.filter((a) => (a.kind === 'plan' ? a.jobs.some((j) => j.room === name) : a.room === name));
function stateOf(room) {
  const c = jobOf(room.text);
  if (asksOf(room.text).length) return ['need', 'Needs you'];
  if (c && !c.ended) return ['working', c.doing];
  if (c) return [c.state, c.proof ? `${STATE[c.state]}, ${c.proof.verdict}` : STATE[c.state]];
  return ['', room.status || 'Idle'];
}
function showRooms() {
  const rooms = (S.desk.room || []).map((r) => ({ key: r.text, name: r.text, state: stateOf(r) }));
  sync($('rooms'), rooms, (r) => el('button', { class: 'tile-room', 'data-f': 'room', onclick: () => openRoom(r.name) },
    el('span', { class: `mark ${r.state[0]}` }), el('b', null, r.name), el('small', null, r.state[1])));
}
function openRoom(name) {
  inRoom = name;
  $('r-say').value = '';
  view('room');
  $('r-log').scrollTop = $('r-log').scrollHeight;
  $('r-say').focus();
}
const sayRoom = (text) => tell('send', { text: `About ${inRoom}: ${text}`, cid: ++cid });
function whatNow(c) {
  openRoom(c.name);
  sayRoom(`what now? The job ended ${c.proof.verdict}. Give me the next steps as a short list.`);
}
function showRoom() {
  if (shown !== 'room') return;
  const i = (S.desk.room || []).findIndex((r) => r.text === inRoom);
  if (i < 0) return view('ops');
  const room = S.desk.room[i];
  const mine = `About ${inRoom}: `;
  const c = jobOf(inRoom);
  const running = c && !c.ended;
  const log = $('r-log');
  const stay = log.scrollHeight - log.scrollTop - log.clientHeight < 90;
  $('r-name').textContent = inRoom;
  $('r-state').textContent = stateOf(room)[1];
  $('r-say').placeholder = `Tell Zwake about ${inRoom}`;
  const items = S.chat.filter((m) => m.from === inRoom || (m.role === 'you' && m.text.startsWith(mine)))
    .map((m) => ({ key: m.id, role: m.role, from: m.role === 'note' ? 'Zwake' : m.from, text: m.role === 'you' ? m.text.slice(mine.length) : m.text }));
  if (S.turn && S.turn.about === inRoom) items.push({ key: 'live', role: S.turn.text ? 'zwake' : 'note', from: 'Zwake', text: S.turn.text || 'Thinking' });
  if (running) items.push({ key: 'doing', role: 'note', from: 'Zwake', text: `Now: ${c.doing}` });
  if (c && c.proof) items.push({ key: 'proof', card: c });
  if (!items.length) items.push({ key: 'none', role: 'note', from: 'Zwake', text: `Nothing said about ${inRoom} yet. Press a button or type below.` });
  sync(log, items, (m) => (m.card ? proofBox(m.card) : bubble(m)));
  sync($('r-asks'), keyedAsks(asksOf(inRoom)), askCard);
  const job = (label, goal) => [label, () => tell('room_run', { i, text: inRoom, goal })];
  const card = (label, cmd) => [label, () => tell(cmd, { id: c.id })];
  const acts = running
    ? [["What's happening", () => panel('card', c.id)], c.stop && card('Stop', 'card_stop')]
    : [c && c.proof && ['What now?', () => whatNow(c)],
      c && c.proof && c.proof.verdict !== 'PASS' && job('Fix what failed', `Fix what failed in the last job: ${c.task.split('\n')[0]}`),
      job('Continue from dropoff', "Continue from the newest entry in this folder's dropoff.md and finish it"),
      ['Check the work', () => sayRoom('check the work and list what is missing, change nothing')]];
  if (c) acts.push(card('Show files', 'card_folder'));
  sync($('r-acts'), acts.filter(Boolean).map(([label, run], n) => ({ key: `${label}${c ? c.id : ''}${i}`, label, run, first: n === 0 })),
    (b) => el('button', { class: b.first ? 'act go' : 'act', 'data-f': b.label, onclick: b.run }, b.label));
  if (stay) log.scrollTop = log.scrollHeight;
}
$('r-box').addEventListener('submit', (e) => {
  e.preventDefault();
  const text = $('r-say').value.trim();
  if (!text) return;
  $('r-say').value = '';
  const question = asksOf(inRoom).find((a) => a.kind === 'question');
  if (question) tell('answer', { id: question.id, text });
  else sayRoom(text);
});
$('r-say').addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); $('r-box').requestSubmit(); } });

// the Zwake logo means home: the clean opening, what was said folds under Earlier chat
document.querySelector('.brand').addEventListener('click', () => { if ($('new').childElementCount && !S.turn) $('fresh').click(); else $('old').hidden = true; earlier(); });

/* the side panel */
let open = null; // { name, arg, update }
let picked = ymd(new Date());
let month = new Date(new Date().getFullYear(), new Date().getMonth(), 1);

const section = (title, ...kids) => [el('h3', null, title), ...kids];
const none = (text) => el('p', { class: 'none' }, text);
/** Shows items with their place in Rust's list, both are sent back so a changed list is never hit by mistake */
const placed = (list) => (S.desk[list] || []).map((x, i) => ({ ...x, i, list, key: `${i}:${x.text}` }));
const TASK = { empty: 'not started', half: 'half done', done: 'done', removed: 'dropped' };
function item(x, sub) {
  const state = x.state || (x.done ? 'done' : 'empty');
  const at = { list: x.list, i: x.i, text: x.text };
  const tick = x.list === 'event' ? null : el('button', {
    class: `tick ${state}`, 'data-f': 'tick', role: 'checkbox', 'aria-checked': state === 'half' ? 'mixed' : String(state === 'done'),
    'aria-label': `${x.text}, ${TASK[state]}`, title: x.state ? 'Click: half done, done, dropped' : null, onclick: () => tell('toggle', at),
  });
  const canGo = x.list !== 'event' || !x.from || x.from === 'Main';
  return el('div', { class: `item${state === 'done' || state === 'removed' ? ' off' : ''}` }, tick,
    el('div', null, x.text, sub && el('small', null, sub)),
    canGo && el('button', { class: 'x', 'data-f': 'x', 'aria-label': `Remove ${x.text}`, onclick: () => remove(at) }, '\u00d7'));
}
let removed = false;
function remove(at) { removed = true; tell('delete', at); }
/** One quiet line, the other fields show once you type */
function adder(list, hint, fields, more) {
  const inputs = fields.map(([name, type, label]) => el('input', { class: 'more', name, type, placeholder: label, 'aria-label': label }));
  const text = el('input', { name: 'text', placeholder: hint, 'aria-label': hint, autocomplete: 'off' });
  return el('form', { class: 'adder', onsubmit: (e) => {
    e.preventDefault();
    const values = Object.fromEntries(inputs.map((n) => [n.name, n.value]));
    if (values.when) [values.date, values.time] = values.when.split('T');
    if (text.value.trim()) tell('add', { list, text: text.value, ...(more ? more() : {}), ...values });
    e.target.reset();
    text.focus();
  } }, text, ...inputs, el('button', { class: 'go' }, 'Add'));
}
const askZwake = (label, text) => el('button', { class: 'wide', onclick: () => { view('chat'); submit(text); } }, label);

const PANELS = {
  today: ['Today', (body) => {
    const cal = el('div', { class: 'cal' });
    const day = el('h3');
    const plan = el('div');
    const events = el('div');
    const week = el('div');
    const onDay = () => ({ date: picked });
    body.append(cal, day, plan, adder('plan', 'Add to the plan', [['time', 'time', 'Time']], onDay), askZwake('Plan my day for me', 'Plan my day and this week from my tasks, calendar and reminders.'),
      ...section('Calendar', events, adder('event', 'Add an event', [['time', 'time', 'Time']], onDay)), ...section('This week', week, adder('week', 'Add a goal for the week', [])));
    return () => {
      drawMonth(cal);
      const isToday = picked === ymd(new Date());
      day.textContent = isToday ? 'Plan for today' : `Plan for ${new Date(`${picked}T12:00`).toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long' })}`;
      const byTime = (a, b) => (a.time || '99').localeCompare(b.time || '99');
      fill(plan, placed('plan').filter((p) => p.date === picked).sort(byTime), (x) => item(x, x.time), 'Nothing planned.');
      fill(events, placed('event').filter((p) => p.date === picked).sort(byTime), (x) => item(x, [x.time, x.from !== 'Main' && x.from].filter(Boolean).join(', ')), 'No events.');
      fill(week, placed('week'), (x) => item(x), 'No goals yet.');
    };
  }],
  tasks: ['Tasks', (body) => {
    const todo = el('div');
    const old = el('div');
    const sum = el('summary');
    const more = el('details', null, sum, old);
    const remind = el('div');
    body.append(todo, adder('task', 'Add a task', [['extra', 'text', 'Note']]), more, ...section('Reminders', remind, adder('reminder', 'Add a reminder', [['when', 'datetime-local', 'When']])));
    return () => {
      const all = placed('task');
      const over = all.filter((t) => t.state === 'done' || t.state === 'removed');
      fill(todo, all.filter((t) => !over.includes(t)), (x) => item(x, x.extra), 'No open tasks.');
      fill(old, over, (x) => item(x, x.extra), '');
      more.hidden = !over.length;
      sum.textContent = `Finished (${over.length})`;
      fill(remind, placed('reminder').sort((a, b) => a.done - b.done || (a.when || '9').localeCompare(b.when || '9')), (x) => item(x, x.when), 'No reminders.');
    };
  }],
  study: ['Study', (body) => {
    const big = el('div', { class: 'big', role: 'timer' });
    const bar = el('i');
    const go = el('button', { class: 'go', onclick: () => tell('timer_toggle') });
    const topics = el('div');
    body.append(big, el('div', { class: 'bar' }, bar), el('div', { class: 'btns' }, go, el('button', { class: 'quiet', onclick: () => tell('timer_reset') }, 'Reset')), el('div', { class: 'btns', id: 'lengths' },
      ...[15, 25, 50].map((m) => el('button', { class: 'quiet', onclick: () => tell('timer_minutes', { minutes: m }) }, `${m} min`))),
      ...section('Topics', topics, adder('study', 'Add a topic', [['extra', 'text', 'Note']]), askZwake('Make me a study plan', 'Help me prepare a study plan for my active study topics and upcoming exams.')));
    return () => {
      big.textContent = clock(S.timer.left || 0);
      bar.style.width = `${100 * (1 - (S.timer.left || 0) / (S.timer.total || 1))}%`;
      go.textContent = S.timer.running ? 'Pause' : 'Start';
      fill(topics, placed('study'), (x) => item(x, [x.room, x.extra].filter(Boolean).join(', ')), 'No topics yet.');
    };
  }],
  projects: ['Projects', (body) => {
    const rooms = el('div');
    body.append(el('p', { class: 'say' }, 'Folders Zwake can work in. Drop a folder on this window to add it.'), rooms, adder('room', 'Add a project by name', [['extra', 'text', 'Its folder, like D:\\Uni']]));
    return () => fill(rooms, placed('room'), (x) => {
      const at = { i: x.i, text: x.text };
      const job = el('form', { class: 'adder', onsubmit: (e) => { e.preventDefault(); const goal = e.target.goal.value; if (goal.trim()) { tell('room_run', { ...at, goal }); e.target.reset(); view('ops'); } } },
        el('input', { name: 'goal', placeholder: 'Give it a job', 'aria-label': `A job for ${x.text}`, autocomplete: 'off', 'data-f': 'goal' }), el('button', { class: 'go' }, 'Start'));
      return el('div', { class: 'room' }, el('div', { class: 'item' }, el('div', null, x.text, el('small', null, [x.extra, x.status].filter(Boolean).join(', '))),
        el('button', { class: 'quiet', 'data-f': 'open', onclick: () => tell('room_open', at) }, 'Open'),
        el('button', { class: 'x', 'data-f': 'x', 'aria-label': `Remove ${x.text}`, onclick: () => remove({ list: 'room', ...at }) }, '\u00d7')), job);
    }, 'No projects yet.');
  }],
  files: ['DropPoint', (body) => {
    const all = el('div');
    body.append(el('p', { class: 'say' }, 'Drop files anywhere on this window. Zwake keeps a copy here and can put it in the right project.'), all, el('button', { class: 'wide', onclick: () => tell('open_droppoint') }, 'Open the folder'));
    return () => fill(all, S.files.all.map((text) => ({ text, key: text })), (x) => el('div', { class: 'item' }, el('div', null, x.text)), 'Nothing here yet.');
  }],
  phone: ['Phone', (body) => {
    const state = el('p', { class: 'say', role: 'status' });
    const flip = el('button', { class: 'go', onclick: () => tell('phone_link', { on: !(S.phone || {}).on }) });
    const link = el('input', { readonly: 'readonly', 'aria-label': 'Pairing link' });
    const copy = el('button', { class: 'quiet', onclick: () => navigator.clipboard.writeText(link.value).then(() => toast('Copied, keep it private')) }, 'Copy');
    const pair = el('div', { class: 'adder' }, link, copy);
    const talk = el('div');
    const write = el('form', { class: 'adder', onsubmit: (e) => { e.preventDefault(); tell('phone_say', { text: e.target.text.value }); e.target.reset(); } },
      el('input', { name: 'text', placeholder: 'Message your phone', 'aria-label': 'Message your phone', autocomplete: 'off' }), el('button', { class: 'go' }, 'Send'));
    const got = el('div');
    const sent = el('div');
    body.append(state, el('div', { class: 'btns' }, flip), pair,
      ...section('Messages', talk, write),
      ...section('From your phone', got, el('button', { class: 'wide', onclick: () => tell('phone_open') }, 'Open the folder')),
      ...section('To your phone', el('p', { class: 'say' }, 'Drop a file on this window while this page is open.'), sent));
    const file = (x) => el('div', { class: 'item' }, el('div', null, x.text));
    const names = (list) => (list || []).map((text) => ({ text, key: text }));
    return () => {
      const p = S.phone || {};
      const last = p.seen ? `Last seen ${new Date(p.seen * 1000).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })}.` : 'Not seen yet.';
      state.textContent = !p.on ? 'The phone link is off.' : p.connected ? 'Phone connected.' : `Waiting for the phone. ${last}`;
      flip.textContent = p.on ? 'Turn off' : 'Turn on';
      pair.hidden = !p.link;
      if (link.value !== p.link) link.value = p.link || '';
      fill(talk, (p.msgs || []).map((m, i) => ({ ...m, key: `${i} ${m.pc} ${m.text}` })), (m) => el('div', { class: 'item' }, el('div', null, m.text, el('small', null, m.pc ? 'You' : 'Phone'))), 'Nothing yet.');
      fill(got, names(p.got), file, 'Nothing yet.');
      fill(sent, names(p.sent), file, 'Nothing yet.');
    };
  }],
  settings: ['Settings', (body) => {
    const themes = el('div');
    const cals = el('p', { class: 'say' });
    const again = el('button', { class: 'wide', onclick: () => tell('sync_calendar') });
    const link = el('form', { class: 'adder', onsubmit: (e) => { e.preventDefault(); tell('add_calendar', { url: e.target.url.value }); e.target.reset(); } },
      el('input', { name: 'url', placeholder: 'Paste a private .ics link', 'aria-label': 'Private calendar link', autocomplete: 'off' }), el('button', { class: 'go' }, 'Add'));
    const keys = [['Enter', 'Send'], ['Shift+Enter', 'New line'], ['Esc', 'Close the pop up, or stop the answer'], ['Ctrl+1', 'Chat'], ['Ctrl+2', 'Operations'], ['F1 to F4', 'Today, Tasks, Study, Projects'], ['Ctrl + and -', 'Bigger and smaller']];
    const auto = el('input', { type: 'checkbox', onchange: (e) => tell('auto_models', { on: e.target.checked }) });
    const rules = el('textarea', { rows: '14', spellcheck: 'false', 'aria-label': 'ZWAKE.md', oninput: () => { rules.dirty = true; } });
    const where = el('p', { class: 'say' });
    const save = el('button', { class: 'go', onclick: () => { tell('save_rules', { text: rules.value }); rules.dirty = false; toast('Rules saved'); } }, 'Save rules');
    const found = el('p', { class: 'say', id: 'checked', role: 'status' });
    tell('rules');
    body.append(...section('Models', el('label', { class: 'check' }, auto, ' Zwake picks the model for each job')),
      ...section('Your rules for every Zwake (ZWAKE.md)', where, rules, save),
      ...section('Intro', el('button', { class: 'wide', onclick: () => { panel(null); $('intro').classList.remove('out', 'named', 'blade'); intro(); } }, 'Replay intro')),
      ...section('Colours', themes), ...section('Calendar', cals, link, again), ...section('Keys', el('dl', { class: 'facts' }, ...keys.flatMap(([k, what]) => [el('dt', null, k), el('dd', null, what)]))),
      ...section('Closing', el('p', { class: 'say' }, 'Closing the window lets running work finish. Open Zwake again to see it.'), el('button', { class: 'wide bad', onclick: () => tell('quit') }, 'Stop all work and quit')),
      ...section('Ping', el('button', { class: 'wide', onclick: () => tell('ping') }, 'Play the ping')),
      ...section(`Version ${S.about.version}`, el('p', { class: 'say' }, S.about.news), el('button', { class: 'wide', onclick: () => tell('check_update') }, 'Check for updates'), found));
    return () => {
      sync(themes, S.theme.choices.map((t) => ({ ...t, key: t.name, on: t.name === S.theme.name })), (t) => {
        const swatch = [t.bg, t.fg, t.accent].map((c) => { const b = el('b'); b.style.background = c; return b; });
        return el('button', { class: 'theme', 'data-f': 'theme', 'aria-pressed': String(t.on), onclick: () => tell('theme', { name: t.name }) }, el('i', null, ...swatch), t.label, t.on && el('em', null, 'In use'));
      });
      if (S.rules) {
        auto.checked = S.rules.auto;
        where.textContent = S.rules.path;
        // never over what he is typing
        if (!rules.dirty && rules.value !== S.rules.text) rules.value = S.rules.text;
      }
      const n = S.desk.calendars || 0;
      cals.textContent = n ? `${many(n, 'calendar')} connected.` : 'Connect Google or Outlook with their private .ics link.';
      again.hidden = !n;
      again.textContent = S.desk.syncing ? 'Syncing' : 'Sync now';
    };
  }],
  card: ['', (body, id) => () => {
    const c = S.cards.find((x) => x.id === id);
    if (!c) return panel(null);
    $('panel-title').textContent = c.name;
    const same = JSON.stringify({ ...c, heard: 0 });
    if (body.same === same) return undefined;
    body.same = same;
    const facts = [['State', c.needs ? 'Needs you' : STATE[c.state]], ['Asked for', c.task], ['Now', c.doing !== c.task && c.doing], ['Folder', c.folder], ['Foreman', c.foreman], ['Cost', c.cost]].filter(([, v]) => v);
    body.replaceChildren(
      ...(c.needs ? [el('p', { class: 'result bad' }, `Needs you: ${c.needs}`), !c.answer && !c.result && el('p', { class: 'say' }, 'Answer it in its own window.')].filter(Boolean) : []),
      ...(c.note ? [el('p', { class: 'say' }, c.note)] : []),
      el('div', { class: 'btns' }, ...cardButtons(c).filter(Boolean)),
      el('h3', null, 'About'), el('dl', { class: 'facts' }, ...facts.flatMap(([k, v]) => [el('dt', null, k), el('dd', null, v)]), el('dt', null, c.ended ? 'Ended' : c.since ? 'Working for' : 'Last heard'), el('dd', null, cardTime(c) || 'never')),
      ...(c.proof ? section('Proof', proofBox(c)) : []),
      ...(c.result ? section('Result', el('p', { class: 'result' }, c.result)) : []),
      ...(c.log && c.log.length ? section(c.ended ? 'What happened' : 'Live, newest first', el('ol', { class: 'story' }, ...[...c.log].reverse().map(([at, what]) => el('li', null, el('time', null, new Date(at * 1000).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })), el('span', null, what))))) : []));
    moveTime();
    return undefined;
  }],
};
function fill(box, items, make, empty) {
  sync(box, items, make);
  if (!items.length && empty) box.replaceChildren(none(empty));
}
function drawMonth(box) {
  const start = (month.getDay() + 7) % 7;
  const days = new Date(month.getFullYear(), month.getMonth() + 1, 0).getDate();
  const busy = new Set([...(S.desk.event || []).map((e) => e.date), ...(S.desk.plan || []).filter((p) => !p.done).map((p) => p.date), ...(S.desk.reminder || []).filter((r) => !r.done).map((r) => r.when.slice(0, 10))]);
  const same = JSON.stringify([ymd(month), picked, [...busy], ymd(new Date())]);
  if (box.same === same) return;
  box.same = same;
  const held = box.contains(document.activeElement) && document.activeElement.dataset.f;
  const turn = (by, label, sign) => el('button', { class: 'quiet', 'data-f': label, 'aria-label': label, onclick: () => { month = new Date(month.getFullYear(), month.getMonth() + by, 1); open.update(); } }, sign);
  const cells = [];
  for (let d = 1; d <= days; d++) {
    const date = ymd(new Date(month.getFullYear(), month.getMonth(), d));
    const cls = [date === ymd(new Date()) && 'today', date === picked && 'on', busy.has(date) && 'has'].filter(Boolean).join(' ');
    const cell = el('button', { class: cls, 'data-f': date, 'aria-pressed': String(date === picked), 'aria-label': `${d} ${month.toLocaleDateString('en-GB', { month: 'long' })}${busy.has(date) ? ', has something' : ''}`, onclick: () => { picked = date; open.update(); } }, String(d));
    if (d === 1) cell.style.gridColumnStart = start + 1;
    cells.push(cell);
  }
  box.replaceChildren(el('header', null, el('b', null, month.toLocaleDateString('en-GB', { month: 'long', year: 'numeric' })), turn(-1, 'Month before', '\u2039'), turn(1, 'Month after', '\u203a')),
    el('div', { class: 'grid' }, ...['Su', 'Mo', 'Tu', 'We', 'Th', 'Fr', 'Sa'].map((d) => el('span', null, d)), ...cells));
  if (held) box.querySelector(`[data-f="${held}"]`)?.focus();
}
/** The page behind the pop up can't be clicked or tabbed into */
function behind(on) {
  $('scrim').hidden = !on;
  for (const n of document.querySelectorAll('nav, main')) n.inert = on;
}
function panel(name, arg) {
  const back = open && open.from;
  if (!name || (open && open.name === name && open.arg === arg)) {
    open = null;
    $('panel').hidden = true;
    behind(false);
    (back && back.isConnected && back.offsetParent ? back : say).focus();
  } else {
    const [title, build] = PANELS[name];
    const body = $('panel-body');
    body.replaceChildren();
    body.same = null;
    body.scrollTop = 0;
    $('panel-title').textContent = title;
    $('panel').hidden = false;
    behind(true);
    open = { name, arg, from: open ? open.from : document.activeElement };
    open.update = build(body, arg);
    open.update();
    if (open) $('panel-title').focus();
  }
  const aimed = !!open && open.name === 'phone';
  tell('phone_aim', { on: aimed });
  $('drop').firstElementChild.textContent = aimed ? 'Let go to send it to your phone' : 'Let go to save it in DropPoint';
  $('drop').lastElementChild.hidden = aimed;
  if (aimed) { heard = fromPhone(); $('n-phone').textContent = ''; }
  marks();
}
$('panel-close').onclick = () => panel(null);
$('scrim').onclick = () => panel(null);

/* moving around */
let shown = 'chat';
function view(name) {
  shown = name;
  $('chat').hidden = name !== 'chat';
  $('ops').hidden = name !== 'ops';
  $('room').hidden = name !== 'room';
  if (name === 'room') showRoom();
  $('calendar').hidden = name !== 'calendar';
  if (name === 'calendar') showCalendar();
  $('metrics').hidden = name !== 'metrics';
  if (name === 'metrics') { tell('metrics'); showMetrics(); }
  $('usage').hidden = name !== 'usage';
  if (name === 'usage') { tell('usage'); tell('limits'); showUsage(); showLimits(); }
  if (open) panel(null);
  if (name === 'chat') { sizeBox(); say.focus(); }
  marks();
}
function marks() {
  for (const b of document.querySelectorAll('.nav')) {
    const on = b.dataset.view ? b.dataset.view === (shown === 'room' ? 'ops' : shown) : !!open && open.name === b.dataset.panel;
    b.classList.toggle('on', on && b.id !== 'side-timer');
    b.setAttribute(b.dataset.view ? 'aria-current' : 'aria-expanded', String(on));
  }
}
for (const b of document.querySelectorAll('[data-view]')) b.addEventListener('click', () => view(b.dataset.view));
for (const b of document.querySelectorAll('[data-panel]')) b.addEventListener('click', () => panel(b.dataset.panel));
addEventListener('keydown', (e) => {
  if (!$('intro').hidden) { e.preventDefault(); return endIntro(); }
  if ($('welcome').open) return undefined;
  const key = { F1: 'today', F2: 'tasks', F3: 'study', F4: 'projects' }[e.key];
  if (key) { e.preventDefault(); panel(key); } else if (e.ctrlKey && (e.key >= '1' && e.key <= '5')) { e.preventDefault(); view(['chat', 'ops', 'calendar', 'metrics', 'usage'][e.key - 1]); } else if (e.key === 'Escape') { if (open) panel(null); else if (shown === 'room') view('ops'); else if (S.turn) tell('stop'); }
  return undefined;
});

/* counts, greeting, notices */
function showCounts() {
  const today = ymd(new Date());
  const plan = (S.desk.plan || []).filter((p) => p.date === today && !p.done).length;
  const tasks = (S.desk.task || []).filter((t) => t.state === 'empty' || t.state === 'half').length;
  const due = (S.desk.reminder || []).filter((r) => !r.done && r.when && r.when.slice(0, 10) <= today).length;
  const need = S.cards.some((c) => c.needs);
  const work = S.cards.filter((c) => c.state === 'working').length;
  const put = (id, text, red) => { const n = $(id); n.textContent = red ? '' : text || ''; n.className = red ? 'need' : ''; if (red) n.setAttribute('aria-label', 'needs you'); else n.removeAttribute('aria-label'); };
  put('n-chat', '', S.asks.length > 0);
  put('n-ops', work, need);
  put('n-today', plan);
  put('n-tasks', tasks);
  put('n-files', S.files.all.length);
  const h = new Date().getHours();
  $('greet').textContent = `Good ${h < 5 ? 'evening' : h < 12 ? 'morning' : h < 18 ? 'afternoon' : 'evening'}, Eng.Awni`;
  const bits = [plan && `${many(plan, 'thing')} left on today's plan`, due && `${many(due, 'reminder')} due`, tasks && many(tasks, 'open task'), work && many(work, 'session') + ' working'].filter(Boolean);
  $('sum').textContent = bits.length ? `${bits.join(', ')}.` : 'Nothing is waiting for you. Say what you want done and Zwake plans it first.';
}
let toastEnd;
function toast(text, undo) {
  $('toast').firstElementChild.textContent = text;
  $('toast').lastElementChild.hidden = !undo;
  $('toast').hidden = false;
  clearTimeout(toastEnd);
  toastEnd = setTimeout(() => { $('toast').hidden = true; }, 6000);
}
$('toast').lastElementChild.onclick = () => { tell('undo'); $('toast').hidden = true; };
for (const [label, text] of [['Plan my day', 'Plan my day and this week from my tasks, calendar and reminders.'], ['What is due this week?', 'What is due this week? Check my tasks, plans and calendar.'], ['Check my tasks', 'Look at my open tasks and reminders and tell me what matters most.']]) {
  $('ideas').append(el('button', { onclick: () => { submit(text); say.focus(); } }, label));
}

/* first run and intro */
const STEPS = [
  ['Say it in your own words', 'Zwake is your assistant. Write what you want done, short or long, and it comes back with a plan.', 'Like: check my uni folder and tell me what is missing'],
  ['Nothing starts without your yes', 'When a plan is ready or an agent needs permission, one line shows above the box. You say yes or no.', 'You can stop anything, any time'],
  ['Watch it work', 'Every session is a card in Operations. A red mark means it needs you. Drop files anywhere on the window to hand them over.', 'Closing the window does not stop the work'],
];
let step = 0;
function showStep() {
  [$('w-title').textContent, $('w-text').textContent, $('w-say').textContent] = STEPS[step];
  $('w-step').textContent = `${step + 1} of ${STEPS.length}`;
  $('w-next').textContent = step === STEPS.length - 1 ? 'Start' : 'Next';
  $('w-skip').hidden = step === STEPS.length - 1;
}
$('w-next').onclick = () => { if (++step < STEPS.length) showStep(); else $('welcome').close(); };
$('w-skip').onclick = () => $('welcome').close();
$('welcome').addEventListener('close', () => { tell('welcome_done'); say.focus(); });
function afterIntro() {
  if (S.about.welcome) { showStep(); $('welcome').showModal(); $('w-next').focus(); } else say.focus();
}
function endIntro() {
  if ($('intro').hidden || $('intro').classList.contains('out')) return;
  $('intro').classList.add('out');
  setTimeout(() => { $('intro').hidden = true; afterIntro(); }, calm ? 0 : 250);
}
/** The logo's red dissolve played backwards: its own pixels fly in red and land in their colour */
function intro() {
  const logo = new Image();
  logo.onerror = afterIntro;
  logo.onload = () => {
    $('intro').hidden = false;
    const c = $('intro').querySelector('canvas').getContext('2d', { willReadFrequently: true });
    c.drawImage(logo, 0, 0, 96, 39);
    const data = c.getImageData(0, 0, 96, 39).data;
    const dots = [];
    for (let i = 0; i < data.length; i += 4) {
      if (data[i] + data[i + 1] + data[i + 2] > 60) {
        const x = (i / 4) % 96;
        dots.push({ x, y: Math.floor(i / 4 / 96), at: x * 7 + Math.random() * 260, dx: 6 + Math.random() * 16, dy: (Math.random() - 0.5) * 14, color: `rgb(${data[i]},${data[i + 1]},${data[i + 2]})` });
      }
    }
    const begin = performance.now();
    const draw = (time) => {
      if ($('intro').hidden) return;
      const t = time - begin;
      c.fillStyle = '#000';
      c.fillRect(0, 0, 96, 39);
      for (const d of dots) {
        const left = 1 - Math.min(1, Math.max(0, (t - d.at) / 260));
        if (left === 1) continue;
        c.fillStyle = left > 0.25 ? '#ff4d5e' : d.color;
        c.fillRect(Math.round(d.x + d.dx * left * left), Math.round(d.y + d.dy * left * left), 1, 1);
      }
      if (t > 900) $('intro').classList.add('named');
      // the wordmark first, then it gives way to the blade emblem
      if (t > 1700) $('intro').classList.add('blade');
      if (t > 3100) endIntro(); else requestAnimationFrame(draw);
    };
    requestAnimationFrame(draw);
  };
  logo.src = 'wordmark.svg';
}
$('intro').onclick = endIntro;

/** Pixel art stays sharp only at whole screen pixels, and Windows is often at 125 or 150 percent */
function fitPixels() {
  const fit = (node, art, want) => { node.style.width = `${art * Math.max(1, Math.round((want / art) * devicePixelRatio)) / devicePixelRatio}px`; node.style.height = 'auto'; };
  fit(document.querySelector('.brand img'), 32, 32);
  fit($('hero'), 48, innerHeight <= 600 ? 96 : 144);
  fit($('intro').firstElementChild, 96, 480);
}
addEventListener('resize', fitPixels);
fitPixels();

/** The start logo, alive: the Z is the icon's own pixels, the two waves are redrawn so they flow, the red pixels drift off */
function hero() {
  const INK = { W: '#fffba0', Y: '#fff601', y: '#d9a400', d: '#9c7400', A: '#a0fff9', C: '#00f1e7', c: '#00a8a2', e: '#00706c', R: '#ff4d5e' };
  const c = $('hero').getContext('2d');
  fetch('zwake48.txt').then((r) => r.text()).then((text) => {
    const rows = text.trim().split(/\s+/);
    const pixel = (x, y, ink) => { c.fillStyle = INK[ink]; c.fillRect(x, y, 1, 1); };
    const spray = [];
    rows.forEach((row, y) => [...row].forEach((ink, x) => { if (y >= 31 && x >= 34 && ink !== '.') spray.push({ x, y, ink }); }));
    let beat = 0;
    const draw = () => {
      c.clearRect(0, 0, 48, 48);
      rows.slice(0, 31).forEach((row, y) => [...row].forEach((ink, x) => { if (ink !== '.') pixel(x, y, ink); }));
      // same height, length and thickness as the icon's waves (zwake-icon.py), only the phase moves
      for (const [from, top] of [[2, 33], [9, 41]]) {
        for (let x = from; x <= 34; x++) {
          const y = top + Math.floor(2.1 * Math.sin((x - beat) * Math.PI / 9) + 0.5);
          pixel(x, y, 'A'); pixel(x, y + 1, 'C'); pixel(x, y + 2, 'C'); pixel(x, y + 3, 'e');
        }
      }
      for (const p of spray) {
        const gone = (beat + p.x * 3 + p.y) % 12;
        c.globalAlpha = 1 - gone / 14;
        pixel(p.x + Math.floor(gone / 2), p.y - Math.floor(gone / 6), p.ink);
      }
      c.globalAlpha = 1;
    };
    draw();
    // nothing to draw when the start screen is out of sight or Windows has animations off
    setInterval(() => { if (!calm && !document.hidden && $('hero').offsetParent) { beat++; draw(); } }, 100);
  });
}
hero();

/* what Rust calls */
const show = {
  about: () => { $('news').replaceChildren(el('b', null, `New in ${S.about.version}`), S.about.news); },
  theme: () => {
    for (const [name, color] of Object.entries(S.theme.colors)) document.documentElement.style.setProperty(`--${name}`, color);
    document.documentElement.classList.toggle('light', S.theme.light);
    document.documentElement.classList.toggle('soft', !S.theme.light && S.theme.colors.bg !== '#000000');
  },
  chat: showChat, turn: showChat, asks: () => { showAsks(); showCounts(); }, cards: () => { showCards(); showCounts(); }, files: () => {
    sync($('chips'), S.files.attached.map((name) => ({ name, key: name })), (f) => el('span', { class: 'chip' }, f.name, el('button', { type: 'button', class: 'quiet', 'aria-label': `Leave out ${f.name}`, onclick: () => tell('detach', { name: f.name }) }, '\u00d7')));
    sizeBox();
    showCounts();
  },
  desk: () => {
    showCounts();
    if (removed && S.desk.undo) toast('Removed', true);
    removed = false;
  },
  timer: () => {
    $('side-timer').hidden = !S.timer.running;
    $('side-timer').textContent = clock(S.timer.left || 0);
    $('side-timer').setAttribute('aria-label', 'Focus timer');
  },
};
/* the calendar page: a pixel month and the picked day */
const KINDS = [['plan', 'Plans', 'Add to the plan'], ['event', 'Events', 'Add an event'], ['reminder', 'Reminders', 'Add a reminder']];
const dayOf = (kind, x) => (kind === 'reminder' ? (x.when || '').slice(0, 10) : x.date);
const noon = (date) => new Date(`${date}T12:00`);
const lists = {};

function byDay() {
  const days = new Map();
  for (const [kind] of KINDS) {
    for (const x of S.desk[kind] || []) {
      const date = dayOf(kind, x);
      if (!days.has(date)) days.set(date, []);
      days.get(date).push({ kind, text: x.text, done: !!x.done });
    }
  }
  return days;
}

/** Little squares thrown from where he clicked */
function pop(x, y) {
  if (calm) return;
  for (let i = 0; i < 10; i++) {
    const bit = el('i', { class: `pop t${i % 3}` });
    const angle = (i / 10) * Math.PI * 2;
    bit.style.left = `${x}px`;
    bit.style.top = `${y}px`;
    bit.style.setProperty('--x', `${Math.cos(angle) * 46}px`);
    bit.style.setProperty('--y', `${Math.sin(angle) * 46}px`);
    bit.onanimationend = () => bit.remove();
    document.body.append(bit);
  }
}

function go(date) {
  picked = date;
  month = new Date(noon(date).getFullYear(), noon(date).getMonth(), 1);
  showCalendar();
  $('cal-grid').querySelector(`[data-date="${date}"]`)?.focus();
}

function showCalendar() {
  if ($('calendar').hidden) return;
  const today = ymd(new Date());
  const days = byDay();
  const first = ymd(month);
  const count = new Date(month.getFullYear(), month.getMonth() + 1, 0).getDate();
  const same = JSON.stringify([first, picked, today, [...days]]);
  const grid = $('cal-grid');
  if (grid.same !== same) {
    // slide only when the month changes, not on every tick of a box
    const from = grid.first && grid.first !== first ? (first > grid.first ? 'from-right' : 'from-left') : '';
    const held = grid.contains(document.activeElement) && document.activeElement.dataset.date;
    grid.same = same;
    grid.first = first;
    const tiles = [];
    for (let d = 1; d <= count; d++) {
      const date = ymd(new Date(month.getFullYear(), month.getMonth(), d));
      const items = days.get(date) || [];
      const todo = items.filter((i) => i.kind !== 'event');
      const cleared = todo.length > 0 && todo.every((i) => i.done);
      const open = items.filter((i) => !i.done);
      const tile = el('button', {
        class: ['tile', date === today && 'now', date === picked && 'on', date < today && 'past'].filter(Boolean).join(' '),
        'data-date': date,
        'aria-pressed': String(date === picked),
        'aria-label': `${noon(date).toLocaleDateString('en-GB', { day: 'numeric', month: 'long' })}, ${open.length ? many(open.length, 'thing') : cleared ? 'all done' : 'nothing'}`,
        onclick: (e) => { pop(e.clientX, e.clientY); go(date); },
      },
      el('b', null, String(d)),
      ...open.slice(0, 2).map((i) => el('span', { class: `line ${i.kind}` }, i.text)),
      el('span', { class: 'bits' }, ...items.slice(0, 8).map((i) => el('i', { class: `${i.kind}${i.done ? ' done' : ''}` }))),
      cleared && el('img', { class: 'stamp', src: 'mark.png', alt: '' }));
      if (d === 1) tile.style.gridColumnStart = month.getDay() + 1;
      tiles.push(tile);
    }
    grid.className = from;
    grid.replaceChildren(...['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'].map((d) => el('span', null, d)), ...tiles);
    if (held) grid.querySelector(`[data-date="${held}"]`)?.focus();
    $('cal-title').textContent = month.toLocaleDateString('en-GB', { month: 'long', year: 'numeric' });
  }
  $('cal-day').textContent = picked === today ? 'Today' : noon(picked).toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long' });
  for (const [kind] of KINDS) {
    const rows = placed(kind).filter((x) => dayOf(kind, x) === picked);
    lists[kind].hidden = !rows.length;
    fill(lists[kind].lastChild, rows, (x) => item(x, kind === 'reminder' ? (x.when || '').slice(11) : [x.time, x.from && x.from !== 'Main' && x.from].filter(Boolean).join(', ')), '');
  }
  $('cal-none').hidden = KINDS.some(([kind]) => !lists[kind].hidden);
}

for (const [kind, title, hint] of KINDS) {
  lists[kind] = el('section', { class: kind }, el('h3', null, title), el('div'));
  $('cal-lists').append(lists[kind]);
  $('cal-add').append(adder(kind, hint, [['time', 'time', 'Time']], () => ({ date: picked })));
}
const shift = (by) => { month = new Date(month.getFullYear(), month.getMonth() + by, 1); showCalendar(); };
$('cal-back').onclick = () => shift(-1);
$('cal-next').onclick = () => shift(1);
$('cal-today').onclick = () => go(ymd(new Date()));
$('cal-grid').addEventListener('keydown', (e) => {
  const by = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 }[e.key];
  if (!by || !e.target.dataset.date) return;
  e.preventDefault();
  const next = noon(e.target.dataset.date);
  next.setDate(next.getDate() + by);
  go(ymd(next));
});
const deskShown = show.desk;
show.desk = () => { deskShown(); showCalendar(); };
let started = false;
/* the metrics page: rows of [day, room, model, turns, tokens, cost, seconds, passed, failed, uncounted] */
const PERIODS = [['Today', 1], ['7 days', 7], ['All time', 0]];
let period = 7;
const short = (n) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(1)}k` : `${Math.round(n)}`);
const money = (n) => `$${n.toFixed(2)}`;
const hours = (s) => (s >= 3600 ? `${(s / 3600).toFixed(1)} h` : `${Math.round(s / 60)} min`);
function showMetrics() {
  if ($('metrics').hidden) return;
  const { today = '', rows = [] } = S.stats || {};
  const from = period && today ? new Date(Date.parse(today) - (period - 1) * 864e5).toISOString().slice(0, 10) : '';
  const picked = rows.filter((r) => r[0] >= from);
  const sum = (list, i) => list.reduce((n, r) => n + r[i], 0);
  const bars = (title, key, value, format, byName) => {
    const totals = new Map();
    picked.forEach((r) => { const k = r[key]; if (k) totals.set(k, (totals.get(k) || 0) + r[value]); });
    const list = [...totals].filter(([, n]) => n > 0).sort(byName ? (a, b) => (a[0] < b[0] ? -1 : 1) : (a, b) => b[1] - a[1]).slice(byName ? -14 : -100);
    const top = Math.max(1e-9, ...list.map(([, n]) => n));
    return list.length ? [el('h2', {}, title), ...list.map(([name, n]) => {
      const bar = el('i');
      bar.style.width = `${Math.max(1, (100 * n) / top)}%`;
      return el('div', { class: 'row', title: `${name}: ${format(n)}` }, el('span', {}, name), el('div', {}, bar), el('em', {}, format(n)));
    })] : [];
  };
  const tile = (value, label) => el('div', { class: 'tile' }, el('b', {}, value), el('span', {}, label));
  const passed = sum(picked, 7); const failed = sum(picked, 8); const uncounted = sum(picked, 9);
  $('m-period').replaceChildren(...PERIODS.map(([label, days]) => el('button', { class: days === period ? 'on' : 'quiet', 'aria-pressed': String(days === period), onclick: () => { period = days; showMetrics(); } }, label)));
  $('m-body').replaceChildren(...(picked.length ? [
    el('div', { class: 'tiles' }, tile(money(sum(picked, 5)), 'at API prices, not a bill'), tile(short(sum(picked, 4)), 'tokens'), tile(`${sum(picked, 3)}`, 'agent turns'), tile(hours(sum(picked, 6)), 'agents working'), tile(`${passed} of ${passed + failed}`, 'builds passed')),
    ...bars('Tokens per day', 0, 4, short, true), ...bars('Cost per day', 0, 5, money, true), ...bars('Cost per room', 1, 5, money), ...bars('Tokens per room', 1, 4, short), ...bars('Cost per model', 2, 5, money), ...bars('Tokens per model', 2, 4, short),
    el('p', { class: 'note' }, uncounted ? `${uncounted} turns reported no token count. Chat with Zwake itself is not counted here.` : 'Chat with Zwake itself is not counted here.'),
  ] : [el('p', { class: 'note' }, 'Nothing recorded in this period. Numbers appear once a room has worked.')]));
}
show.stats = showMetrics;
$('m-export').onclick = () => tell('export_metrics', { html: new XMLSerializer().serializeToString($('m-body')) });

/* the usage page: pies, and the app list only when asked for. It reads the laptop only while open */
const gb = (mb) => (mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb} MB`);
let ending = '';
let endingUntil = 0;
function pie(title, big, slices) {
  const total = slices.reduce((n, [, v]) => n + v, 0) || 1;
  let at = 0;
  const circle = el('div', { class: 'pie', role: 'img', 'aria-label': `${title}: ${slices.map(([name, , text]) => `${name} ${text}`).join(', ')}` });
  circle.style.background = `conic-gradient(${slices.map(([, v, , colour]) => `var(${colour}) ${(100 * at) / total}% ${(100 * (at += v)) / total}%`).join(', ')})`;
  return el('figure', {}, el('figcaption', {}, el('b', {}, title), el('span', {}, big)), circle,
    el('ul', {}, ...slices.map(([name, , text, colour]) => {
      const dot = el('i');
      dot.style.background = `var(${colour})`;
      return el('li', {}, dot, el('span', {}, name), el('em', {}, text));
    })));
}
function showUsage() {
  if ($('usage').hidden) return;
  const u = S.usage;
  if (!u) return $('u-pies').replaceChildren(el('p', { class: 'note' }, 'Reading your laptop...'));
  const [mine, total, free] = u.memory;
  const used = total - free;
  const own = Math.min(mine, used);
  const pies = [pie('Memory', `${gb(used)} of ${gb(total)}`, [['Zwake and agents', own, gb(own), '--accent'], ['Other apps', used - own, gb(used - own), '--busy'], ['Free', free, gb(free), '--line']])];
  if (u.cpu) {
    const [z, all] = u.cpu;
    const ours = Math.min(z, all);
    pies.push(pie('CPU', `${Math.round(all)}% busy`, [['Zwake and agents', ours, `${ours.toFixed(1)}%`, '--accent'], ['Other apps', all - ours, `${(all - ours).toFixed(1)}%`, '--busy'], ['Free', 100 - all, `${(100 - all).toFixed(1)}%`, '--line']]));
  }
  u.disks.forEach(([name, size, left]) => pies.push(pie(`Disk ${name}`, `${size - left} of ${size} GB`, [['Used', size - left, `${size - left} GB`, '--busy'], ['Free', left, `${left} GB`, '--line']])));
  $('u-pies').replaceChildren(...pies);
  if ($('u-apps').hidden) return;
  if (Date.now() > endingUntil) ending = '';
  $('u-apps').replaceChildren(el('div', { class: 'app head' }, el('span', {}, 'App'), el('em', {}, 'Memory'), el('em', {}, 'CPU'), el('span', {})),
    ...u.apps.map(([name, mem, cpu, count, zwake, canEnd]) => el('div', { class: 'app' },
      el('span', { title: name }, `${name}${count > 1 ? ` (${count})` : ''}${zwake ? ', Zwake' : ''}`), el('em', {}, gb(mem)), el('em', {}, `${cpu.toFixed(1)}%`),
      canEnd ? el('button', { class: ending === name ? 'sure' : 'quiet', onclick: () => {
        if (ending === name) { ending = ''; tell('end_app', { name }); } else { ending = name; endingUntil = Date.now() + 5000; showUsage(); }
      } }, ending === name ? 'Sure? unsaved work is lost' : 'End') : el('span', {}))));
}
show.usage = showUsage;
/* what is left on each subscription: a bar per window, the program's own words when it will not say */
function showLimits() {
  if ($('usage').hidden) return;
  const rows = S.limits;
  if (!rows) return $('u-limits').replaceChildren(el('p', { class: 'note' }, 'Asking your subscriptions what is left...'));
  $('u-limits').replaceChildren(el('h2', {}, 'Subscriptions'), ...rows.map(([who, what, left, resets]) => {
    const name = who.replace(/^./, (c) => c.toUpperCase());
    if (left === undefined) return el('div', { class: 'limit' }, el('span', {}, name), el('p', {}, what));
    const bar = el('i', { class: left < 15 ? 'low' : null });
    bar.style.width = `${left}%`;
    return el('div', { class: 'limit' }, el('span', {}, `${name} ${what}`), el('div', {}, bar), el('em', {}, `${left}% left, resets in ${resets}`));
  }));
}
show.limits = showLimits;
show.update = showUpdate;
const fromPhone = () => ((S.phone || {}).msgs || []).filter((m) => !m.pc).map((m) => m.text).join('\n');
let heard = '';
show.phone = () => {
  const now_ = fromPhone();
  if (now_ === heard) return;
  heard = now_;
  if (open && open.name === 'phone') return;
  $('n-phone').textContent = '1';
  toast(`Phone: ${now_.split('\n').pop().slice(0, 80)}`);
};
show.talk = () => showChat();
show.rules = () => { if (open && open.name === 'settings') open.update(); };
setInterval(() => { if (!$('usage').hidden && !document.hidden) tell('limits'); }, 300000);
$('u-more').onclick = () => {
  const open_ = $('u-apps').hidden;
  $('u-apps').hidden = !open_;
  $('u-more').textContent = open_ ? 'Hide details' : 'Details';
  $('u-more').setAttribute('aria-expanded', String(open_));
  showUsage();
};
setInterval(() => { if (!$('usage').hidden && !document.hidden) tell('usage'); }, 2000);

window.zwake = {
  receive(parts) {
    Object.assign(S, parts);
    for (const name of Object.keys(parts)) if (show[name]) show[name]();
    if (open) open.update();
    if (parts.desk) showRooms();
    showRoom();
    if (!started) {
      started = true;
      sizeStart();
      toEnd();
      if (calm || window.noIntro) afterIntro(); else intro();
    }
  },
  took(n, parts) { for (const id of [...waiting.keys()]) if (id <= n) waiting.delete(id); this.receive(parts); showChat(); },
  notice: (text) => toast(text),
  checked(ready) {
    if (!ready) { const n = $('checked'); if (n) n.textContent = `You are on the latest, ${S.about.version}`; return; }
    later = false;
    view('chat');
    showUpdate();
  },
  dragging: (on) => { $('drop').hidden = !on; },
};
marks();
sizeBox();
tell('ready');
})();
