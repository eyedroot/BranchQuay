const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
(async () => {
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  try {
    const page = await browser.newPage({
      locale: "ko-KR",
      viewport: { width: 1280, height: 820 },
    });
    page.setDefaultTimeout(6000);
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    const port = Number(process.argv[2]);
    assert.ok(port > 0 && port < 65535);
    await page.goto("http://127.0.0.1:" + port + "/");
    await page.click("[data-view=activity]");
    await page.waitForSelector("#events .direct");
    await page.waitForSelector(".wire.direct");
    assert.equal(await page.locator(".wire.direct").count(), 2);
    await page.selectOption("#result", "tcp");
    assert.ok((await page.innerText("#events")).includes("8080"));
    assert.ok((await page.innerText("#events")).includes("PostgreSQL"));
    if (process.env.PREVIEW) await page.screenshot({ path: "target/TCP.png" });
    await page.selectOption("#result", "database");
    const rows = await page.locator("#events .row").allInnerTexts();
    assert.ok(rows.length > 0 && rows.every((s) => s.includes("5432")));
    await page.locator("#events .row").first().click();
    await page.waitForSelector("#inspector .inspector-table");
    const detail = await page.innerText("#inspector");
    assert.ok(
      detail.includes("client") &&
        detail.includes("db") &&
        detail.includes("PostgreSQL") &&
        !detail.includes("SELECT 1"),
    );
    await page.emulateMedia({ colorScheme: "dark" });
    if (process.env.PREVIEW)
      await page.screenshot({ path: "target/Database.png" });
    assert.deepEqual(errors, []);
    console.log(
      "Two TCP edges, PostgreSQL + HTTP server, database filter and direct inspector passed",
    );
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
