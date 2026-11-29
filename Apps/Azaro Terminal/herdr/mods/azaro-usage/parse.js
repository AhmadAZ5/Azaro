// Pure parsers, no Herdr imports, so Node can test them

export function parseTypeperf(out) {
  const row = out.split(/\r?\n/).findLast((l) => /^"\d\d\/\d\d\/\d{4} /.test(l));
  if (!row) return null;
  const [, cpu, freeMb] = row.split(",").map((v) => v.replaceAll('"', "").trim());
  const [c, f] = [cpu, freeMb].map((v) => (v ? Number(v) : NaN));
  // typeperf prints -1 for a CPU sample it could not calculate, the RAM value is still good
  return Number.isFinite(f) && f >= 0 ? { cpu: c >= 0 ? c : null, freeMb: f } : null;
}

export function parseNvidia(out) {
  const nums = out.trim().split(/\r?\n/)[0].split(",").map((v) => (v.trim() ? Number(v) : NaN));
  if (nums.length !== 3 || !nums.every(Number.isFinite)) return null;
  const [gpu, usedMb, totalMb] = nums;
  return { gpu, usedMb, totalMb };
}

const gb = (mb) => (mb / 1024).toFixed(1);

export function formatUsage(sys, totalMb, nv) {
  const ram = sys && totalMb ? `RAM ${gb(totalMb - sys.freeMb)}/${gb(totalMb)} GB` : "RAM n/a";
  const cpu = sys && sys.cpu !== null ? `CPU ${Math.round(sys.cpu)}%` : "CPU n/a";
  const gpu = nv ? `NVIDIA ${nv.gpu}% ${gb(nv.usedMb)}/${gb(nv.totalMb)} GB` : "NVIDIA n/a";
  return [cpu, ram, gpu];
}
