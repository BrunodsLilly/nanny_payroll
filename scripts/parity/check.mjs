// Compare the Rust domain with the reference formula on random synthetic weeks.
// Usage: node scripts/parity/check.mjs [count]   (from the repo root)
// Skipped on purpose, where the Rust domain is deliberately different (see
// docs/designs/2026-12-18-static-site.md): weeks over 40 h that also have daily overtime (the
// reference pays those hours overtime twice), and pay high enough to reach the 32% bracket.
import { execFileSync } from 'node:child_process';
import { calcPay } from './reference.mjs';

const n = Number(process.argv[2] || 20000);
let seed = 12345;
const rnd = (k) => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed % k; };
const cases = [];
while (cases.length < n) {
  const hours = rnd(7000);                   // 0 to 70 h, in hundredths
  const rate = 1500 + rnd(6000);             // $15 to $75
  const dailyOt = rnd(4) === 0 ? rnd(400) : 0;
  if (dailyOt > 0 && hours > 4000) continue;
  // The reference stops at the 24% federal bracket; skip weeks that reach 32%.
  if ((hours / 100) * (rate / 100) * 1.5 * 52 > 200000) continue;
  if (dailyOt > hours) continue;
    const sdi = [120, 130][rnd(2)];
  const allow = rnd(4);
  const tax = rnd(5) === 0 ? 0 : 1;
  cases.push([hours, dailyOt, rate, sdi, allow, tax]);
}
const out = execFileSync('cargo', ['run', '-q', '-p', 'nanny_domain', '--example', 'parity'], {
  input: cases.map((c) => c.join(' ')).join('\n') + '\n', maxBuffer: 1 << 28,
}).toString().trim().split('\n');
let bad = 0;
cases.forEach((c, i) => {
  const r = calcPay({ hours: c[0] / 100, dailyOt: c[1] / 100, rate: c[2] / 100, sdiRate: c[3] / 10000,
    allowances: c[4], incomeTax: c[5] === 1 });
  const js = [r.gross, r.ss, r.medicare, r.sdi, r.fed, r.ca, r.net].map((x) => Math.round(x * 100));
  const rs = out[i].split(' ').map(Number);
  if (js.join() !== rs.join()) {
    if (bad++ < 10) console.log('MISMATCH', c.join(' '), 'js', js.join(' '), 'rust', rs.join(' '));
  }
});
console.log(`${cases.length - bad} of ${cases.length} weeks match to the cent.`);
process.exit(bad ? 1 : 0);
