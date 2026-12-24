// The living background and the cursor's trail. Looks only, nothing here talks to Rust
(() => {
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const canvas = document.getElementById('dots');
  const c = canvas.getContext('2d');
  const REACH = 130, LINK = 90;
  let dots = [], colors = [], w = 0, h = 0, mouse = null, last = 0, lastTrail = 0, frame = 0;

  const readColors = () => { const s = getComputedStyle(document.documentElement); colors = ['--accent', '--busy', '--bad'].map((n) => s.getPropertyValue(n).trim()); };
  function size() {
    const k = devicePixelRatio;
    w = innerWidth; h = innerHeight;
    canvas.width = w * k; canvas.height = h * k;
    c.setTransform(k, 0, 0, k, 0, 0);
    // capped so a big screen does not turn into a heater
    dots = Array.from({ length: Math.min(260, Math.round((w * h) / 6500)) }, (_, i) => {
      const x = Math.random() * w, y = Math.random() * h;
      return { x, y, vx: (Math.random() - 0.5) * 0.35, vy: (Math.random() - 0.5) * 0.35, px: 0, py: 0, s: Math.random() < 0.15 ? 4 : 2, ink: i % 3 };
    });
    draw();
  }
  function draw() {
    c.clearRect(0, 0, w, h);
    const near = [];
    for (const d of dots) {
      // px and py are the push from the cursor, they die out so a dot drifts back to its own way
      if (mouse) {
        const dx = d.x - mouse.x, dy = d.y - mouse.y, far = Math.hypot(dx, dy);
        if (far < REACH && far > 0.1) { const push = (1 - far / REACH) * 0.9; d.px += (dx / far) * push; d.py += (dy / far) * push; }
        if (far < REACH * 1.6) near.push(d);
      }
      d.px *= 0.92; d.py *= 0.92;
      d.x = (d.x + d.vx + d.px + w) % w;
      d.y = (d.y + d.vy + d.py + h) % h;
      c.globalAlpha = near.at(-1) === d ? 0.9 : 0.38;
      c.fillStyle = colors[d.ink];
      c.fillRect(Math.round(d.x), Math.round(d.y), d.s, d.s);
    }
    c.lineWidth = 1;
    for (let i = 0; i < near.length; i++) {
      for (let j = i + 1; j < near.length; j++) {
        const a = near[i], b = near[j], far = Math.hypot(a.x - b.x, a.y - b.y);
        if (far > LINK) continue;
        c.globalAlpha = 0.35 * (1 - far / LINK);
        c.strokeStyle = colors[a.ink];
        c.beginPath(); c.moveTo(a.x, a.y); c.lineTo(b.x, b.y); c.stroke();
      }
    }
    c.globalAlpha = 1;
  }
  function tick(time) {
    requestAnimationFrame(tick);
    if (document.hidden || time - last < 32) return;
    last = time;
    if (frame++ % 30 === 0) readColors();
    draw();
  }

  addEventListener('pointermove', (e) => {
    mouse = { x: e.clientX, y: e.clientY };
    if (still || e.timeStamp - lastTrail < 40) return;
    lastTrail = e.timeStamp;
    const bit = document.createElement('i');
    bit.className = `trail t${frame % 3}`;
    bit.style.left = `${e.clientX + 10}px`;
    bit.style.top = `${e.clientY + 16}px`;
    bit.onanimationend = () => bit.remove();
    document.body.append(bit);
  });
  document.documentElement.addEventListener('pointerleave', () => { mouse = null; });
  addEventListener('resize', size);
  readColors();
  size();
  if (!still) requestAnimationFrame(tick);
})();
