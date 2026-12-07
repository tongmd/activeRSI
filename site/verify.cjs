const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const { join } = require('node:path');
const { chromium } = require('playwright');

async function main() {
  const base = process.env.SITE_URL ?? 'http://127.0.0.1:8765';
  const out = process.env.SCREENSHOTS ?? '/tmp/activersi-site-screenshots';
  await fs.mkdir(out, { recursive: true });
  const browser = await chromium.launch({ executablePath: process.env.CHROME_PATH });
  try {
    for (const [width,height,label] of [[1440,900,'desktop'],[390,844,'mobile']]) {
      const context = await browser.newContext({ viewport: {width,height}, permissions: ['clipboard-read','clipboard-write'] });
      const page = await context.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      page.on('console', entry => { if (entry.type() === 'error') errors.push(entry.text()); });
      const overflow = () => page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
      await page.goto(base, { waitUntil: 'networkidle' });
      assert.equal(await overflow(), false);
      await page.screenshot({ path: join(out, `${label}-en.png`), fullPage: true });
      assert.equal(await page.locator('#prompt-tab').getAttribute('aria-selected'),'true');
      await page.getByRole('button',{name:'Copy agent prompt'}).click();
      assert.match(await page.evaluate(() => navigator.clipboard.readText()),/Preview activersi install/);
      await page.locator('#prompt-tab').focus();
      await page.keyboard.press('ArrowRight');
      assert.equal(await page.locator('#commands').isVisible(),true);
      assert.equal(await overflow(), false);
      await page.screenshot({ path: join(out, `${label}-commands.png`), fullPage: true });
      await page.locator('[data-lang=zh]').click();
      await page.locator('#prompt-tab').click();
      assert.equal(await page.locator('html').getAttribute('lang'),'zh-CN');
      assert.equal(await overflow(),false);
      await page.screenshot({ path: join(out, `${label}-zh.png`), fullPage: true });
      await page.reload();
      assert.equal(await page.locator('html').getAttribute('lang'),'zh-CN');
      for (const path of ['favicon.ico','favicon-96x96.png','activersi-logo.svg','activersi-banner.png','SKILL.md','references/protocol.md']) {
        const response = await context.request.get(`${base}/${path}`);
        assert.equal(response.ok(),true,`${path}: ${response.status()}`);
        const bytes = await response.body();
        if (path === 'favicon.ico') assert.equal(bytes.subarray(0,4).toString('hex'),'00000100');
        if (path.endsWith('.png')) {
          assert.equal(bytes.readUInt32BE(16),path === 'activersi-banner.png' ? 1280 : 96);
          assert.equal(bytes.readUInt32BE(20),path === 'activersi-banner.png' ? 640 : 96);
        }
      }
      assert.deepEqual(errors,[]);
      await context.close();
      console.log(`${label} ${width}×${height}: no overflow or console errors; interactions and assets passed`);
    }
  } finally {
    await browser.close();
  }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
