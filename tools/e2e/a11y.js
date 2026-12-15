// Accessibility audit (docs/18 section 11): runs axe-core (WCAG 2.0/2.1/2.2 A and AA rules) on the main pages of the web app.
// Needs: the web dev server on :3000 proxying a running API, an account, and `npm i axe-core` where playwright is installed.
//   NODE_PATH=... HM_EMAIL=... HM_PASSWORD=... node tools/e2e/a11y.js <team-uuid-with-some-items>
// Result of the run on 2026-12-15: 0 violations on 15 pages (it found low contrast text, small targets and a nested
// control, all fixed in the same change).
const { chromium } = require('playwright'); const fs = require('fs');
const axe = fs.readFileSync(require.resolve('axe-core/axe.min.js'), 'utf8');
const TEAM = process.argv[2];
const pages = ['/signup', '/', '/privacy', '/timeline', '/recall?q=black+screen+countdown+3+months+ago', '/search?q=countdown', '/settings/account', '/settings/billing', '/settings/team', '/save', '/ask', '/map', '/people', '/topics', '/settings'];
(async () => {
  const b = await chromium.launch();
  const p = await b.newPage({ viewport: { width: 1280, height: 900 } });
  // signed-out pages first
  const res = {};
  async function audit(path) {
    await p.goto('http://127.0.0.1:3000' + path); await p.waitForTimeout(1800);
    await p.evaluate(axe);
    const r = await p.evaluate(async () => (await axe.run(document, { runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'] } })).violations.map(v => ({ id: v.id, impact: v.impact, help: v.help, n: v.nodes.length, sample: v.nodes[0].html.slice(0, 110) })));
    res[path] = r;
  }
  await audit('/signup'); await audit('/privacy');
  await p.goto('http://127.0.0.1:3000/');
  await p.fill('input[type=email]', process.env.HM_EMAIL); await p.fill('input[type=password]', process.env.HM_PASSWORD); await p.click('button[type=submit]'); await p.waitForTimeout(2500);
  await p.evaluate(t => sessionStorage.setItem('hypermind.team', t), TEAM);
  for (const path of pages.filter(x => !['/signup', '/privacy'].includes(x))) await audit(path);
  let total = 0;
  for (const [path, v] of Object.entries(res)) { total += v.length; console.log(path, v.length ? '' : 'OK'); for (const x of v) console.log('   ', x.impact, x.id, 'x' + x.n, '-', x.help, '|', x.sample.replace(/\s+/g, ' ')); }
  console.log('violation types:', total);
  await b.close();
})();
