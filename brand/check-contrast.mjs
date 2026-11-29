// Run: node brand/check-contrast.mjs   checks every text colour in the Herdr theme on black
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const lum = (hex) => {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
    .map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
export const ratio = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

assert.equal(ratio("#FFFFFF", "#000000").toFixed(0), "21");
const t = JSON.parse(readFileSync(new URL("../Apps/Azaro Terminal/herdr/themes/azaro.json", import.meta.url)));
const c = t.colors;
// ansi0 is the "black" slot and only needs to show as a dark shape, so it's left out
const text = { foreground: t.foreground, muted: c.muted, working: c.working, blocked: c.blocked, done: c.done, idle: c.idle,
  ...Object.fromEntries(t.ansi.slice(1).map((v, i) => [`ansi${i + 1}`, v])) };
for (const [name, hex] of Object.entries(text)) {
  const r = ratio(hex, t.background);
  console.log(`${name.padEnd(10)} ${hex} ${r.toFixed(1)}:1`);
  assert.ok(r >= 4.5, `${name} is under 4.5:1 on black`);
}
assert.ok(ratio(c.accent_foreground, c.accent) >= 4.5, "button text on yellow");
// Yellow and aqua are about 1.25:1 apart, so blocked and working also differ by shape (label vs spinner)
console.log(`blocked vs working ${ratio(c.blocked, c.working).toFixed(2)}:1`);
console.log("contrast checks passed");
