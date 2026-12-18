// The weekly pay formula from the owner's earlier calculator page (2026 tables), kept as the
// reference the Rust domain must match to the cent. Floating point, rounded with cents().
export const T2026 = {
  ss: 0.062, medicare: 0.0145,
  fedDeduction: 8600,
  fed: [[7500, 0.10], [19900, 0.12], [57900, 0.22], [113200, 0.24]],
  caLowIncome: [18896, 37791], caStd: [5706, 11412], caCredit: 168.30,
  ca: [[0, 0.011], [11079, 0.022], [26264, 0.044], [41452, 0.066], [57542, 0.088], [72724, 0.1023]]
};
function bracketTax(income, table) {
  let tax = 0;
  for (let i = 0; i < table.length; i++) {
    const floor = table[i][0], top = i + 1 < table.length ? table[i + 1][0] : Infinity;
    if (income > floor) tax += (Math.min(income, top) - floor) * table[i][1];
  }
  return tax;
}
export function cents(x) { return Math.round(x * 100 + 1e-7) / 100; }
export function calcPay(o) {
  const T = T2026, hours = Math.max(0, o.hours || 0);
  const weeklyOt = Math.max(hours - 40, 0);
  const ot = Math.min(hours, weeklyOt + Math.max(0, o.dailyOt || 0));
  const regular = hours - ot;
  const regularPay = cents(regular * o.rate), otPay = cents(ot * o.rate * 1.5);
  const gross = cents(regularPay + otPay);
  const ss = cents(gross * T.ss), medicare = cents(gross * T.medicare), sdi = cents(gross * o.sdiRate);
  let fed = 0, ca = 0;
  if (o.incomeTax) {
    const annual = gross * 52;
    fed = cents(bracketTax(annual - T.fedDeduction, T.fed) / 52);
    const two = o.allowances >= 2 ? 1 : 0;
    if (annual > T.caLowIncome[two]) {
      ca = cents(Math.max(0, bracketTax(annual - T.caStd[two], T.ca) - T.caCredit * o.allowances) / 52);
    }
  }
  const withheld = cents(ss + medicare + sdi + fed + ca);
  return { gross, ss, medicare, sdi, fed, ca, net: cents(gross - withheld) };
}
