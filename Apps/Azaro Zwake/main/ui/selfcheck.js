// Runs only with --self-check. Uses the real page the way a person does and reports what it saw to Rust
(async () => {
  const $ = (s) => document.querySelector(s);
  const tell = (result) => window.ipc.postMessage(JSON.stringify({ cmd: 'check', result }));
  const wait = async (what, test) => {
    for (let i = 0; i < 200; i++) { if (test()) return true; await new Promise((r) => setTimeout(r, 25)); }
    seen.failed.push(what);
    return false;
  };
  const type = (text) => {
    const say = $('#say');
    say.value = text;
    say.dispatchEvent(new Event('input'));
    const begin = performance.now();
    say.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', cancelable: true, bubbles: true }));
    return { ms: performance.now() - begin, shown: [...document.querySelectorAll('#new .m.you')].some((m) => m.textContent === text) };
  };
  const settled = () => ![...document.querySelectorAll('#new > *')].some((n) => n.dataset.key.startsWith('w'));
  const seen = { step: 'done', failed: [] };
  try {
    await wait('first data', () => $('#greet').textContent);
    $('#intro').click();
    await wait('first run screens', () => $('#welcome').open);
    for (let i = 0; i < 3; i++) $('#w-next').click();
    seen.welcomeClosed = !$('#welcome').open;

    seen.first = type('check my uni folder');
    seen.working = !$('#work').hidden;
    await wait('Rust took the message', () => settled() && !$('#stop').hidden);
    tell({ step: 'reply', text: 'I will look at it. Is that right?\n<script>window.hacked = 1</script>\nTASK add: Read the brief | today\nRUN: Uni => list what is missing' });
    await wait('plan card', () => $('.ask'));
    seen.reply = $('#new .m.zwake').textContent;
    seen.hacked = window.hacked === 1 || !!$('#new script');
    seen.plan = $('.ask p').textContent;
    [...document.querySelectorAll('.ask button')].find((b) => b.textContent === 'Yes, start').click();
    await wait('job card', () => $('.card .mark.working'));
    $('[data-view=ops]').click();
    seen.card = $('.card').textContent;
    [...document.querySelectorAll('.card button')].find((b) => b.textContent === 'Stop').click();
    await wait('stopped card', () => $('.card .mark.stopped'));

    $('[data-panel=settings]').click();
    [...document.querySelectorAll('.theme')].find((b) => b.textContent.startsWith('Azaro')).click();
    await wait('theme', () => document.documentElement.style.getPropertyValue('--accent') === '#00F1E7');

    $('[data-view=chat]').click();
    const big = 'word '.repeat(10000) + 'end';
    seen.big = type(big);
    await wait('Rust took 50,000 characters', settled);
    seen.bigSame = [...document.querySelectorAll('#new .m.you')].pop().textContent === big;

    seen.popup = window.open('https://example.com') !== null;
    seen.fetch = await fetch('https://example.com').then(() => true, () => false);
    location.href = 'https://example.com/';
    await new Promise((r) => setTimeout(r, 800));
    seen.stillHere = location.hostname.includes('zwake') || location.protocol === 'zwake:';
  } catch (e) { seen.failed.push(String(e)); }
  tell(seen);
})();
