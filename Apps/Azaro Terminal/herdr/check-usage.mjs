// Run: node check-usage.mjs          parser checks
//      node check-usage.mjs --live   also reads this PC (Windows)
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { parseTypeperf, parseNvidia, formatUsage } from "./mods/azaro-usage/parse.js";

const sample = [
  "",
  '"(PDH-CSV 4.0)","\\\\PC\\Processor(_Total)\\% Processor Time","\\\\PC\\Memory\\Available MBytes"',
  '"11/28/2026 14:18:46.260","21.023817","1537.000000"',
  "Exiting, please wait...",
].join("\r\n");

assert.deepEqual(parseTypeperf(sample), { cpu: 21.023817, freeMb: 1537 });
assert.equal(parseTypeperf("Error: No valid counters."), null);
assert.deepEqual(parseTypeperf('"11/28/2026 16:08:08.255","-1","252.000000"'), { cpu: null, freeMb: 252 });
assert.deepEqual(parseTypeperf('"11/28/2026 16:08:08.255"," ","252.000000"'), { cpu: null, freeMb: 252 });
assert.deepEqual(
  parseTypeperf('"11/28/2026 16:08:08.255","-1","252.000000"\r\n"11/28/2026 16:08:09.266","11.5","250.000000"'),
  { cpu: 11.5, freeMb: 250 },
);
assert.equal(parseTypeperf('"11/28/2026 14:18:46.260","3.0"," "'), null);
assert.deepEqual(formatUsage({ cpu: null, freeMb: 2048 }, 16384, null), ["CPU n/a", "RAM 14.0/16.0 GB", "NVIDIA n/a"]);
assert.deepEqual(parseNvidia("0, 242, 8188\r\n"), { gpu: 0, usedMb: 242, totalMb: 8188 });
assert.equal(parseNvidia(""), null);
assert.equal(parseNvidia("[N/A], 242, 8188"), null);
assert.deepEqual(formatUsage({ cpu: 21.4, freeMb: 2048 }, 16384, null), ["CPU 21%", "RAM 14.0/16.0 GB", "NVIDIA n/a"]);
assert.deepEqual(formatUsage(null, null, null), ["CPU n/a", "RAM n/a", "NVIDIA n/a"]);
console.log("parser checks passed");

if (process.argv.includes("--live")) {
  const run = (cmd, args) => execFileSync(cmd, args, { encoding: "utf8" });
  const sys = parseTypeperf(run("typeperf", ["-sc", "2","\\Processor(_Total)\\% Processor Time", "\\Memory\\Available MBytes"]));
  const total = Number(run("powershell", ["-NoProfile", "-Command", "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory"]).trim()) / 1048576;
  const nv = parseNvidia(run("nvidia-smi", ["--query-gpu=utilization.gpu,memory.used,memory.total", "--format=csv,noheader,nounits"]));
  assert.ok(sys && total && nv, "a live reading failed to parse");
  console.log(formatUsage(sys, total, nv).join(" | "));
}
