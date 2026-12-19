const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const net = require("node:net");
const { spawn } = require("node:child_process");

async function availablePort() {
  for (;;) {
    const listener = net.createServer();
    await new Promise((resolve) => listener.listen(0, "127.0.0.1", resolve));
    const port = listener.address().port;
    await new Promise((resolve) => listener.close(resolve));
    if (port < 65535) return port;
  }
}
async function main() {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "branchquay-ui-"));
  const project = path.join(directory, "Studio");
  fs.mkdirSync(project);
  fs.writeFileSync(path.join(project, "index.html"), "<p>Preview</p>");
  const port = await availablePort();
  const server = spawn(
    path.resolve("target/debug/branchquay"),
    ["serve", "--port", String(port)],
    {
      env: { ...process.env, BRANCHQUAY_HOME: path.join(directory, "config") },
      stdio: "ignore",
    },
  );
  let browser;
  try {
    const address = `http://127.0.0.1:${port}/`;
    for (let attempt = 0; ; attempt++) {
      if (server.exitCode !== null)
        throw Error("Server exited before becoming ready");
      try {
        const response = await fetch(address);
        if (response.ok) break;
      } catch {}
      if (attempt === 100) throw Error("Server did not start");
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    browser = await chromium.launch({ channel: "chrome", headless: true });
    const page = await browser.newPage({
      viewport: { width: 1200, height: 800 },
    });
    page.setDefaultTimeout(5000);
    page.on("dialog", (dialog) => dialog.accept());
    page.on("pageerror", (error) => console.error(error));
    await page.goto(address);
    await page.selectOption("#language", "ko");
    assert.equal(await page.locator("#heading").innerText(), "프로젝트");
    await page.click('nav [data-view="settings"]');
    await page.fill('#add-form [name="path"]', project);
    if (process.env.BRANCHQUAY_BLOCK_ADD) {
      await page.route("**/api/add", (route) =>
        route.fulfill({
          status: 400,
          contentType: "application/json",
          body: '{"error":"blocked"}',
        }),
      );
    }
    await page.click("#add-form .primary");
    await page.waitForSelector("#roots .row");
    await page.click('nav [data-view="projects"]');
    await page.waitForSelector(".project");
    await page.fill("#search", "missing");
    assert.equal(await page.locator(".project").count(), 0);
    await page.fill("#search", "Studio");
    assert.equal(await page.locator(".project").count(), 1);
    await page.selectOption("#filter", "running");
    assert.equal(await page.locator(".project").count(), 0);
    await page.selectOption("#filter", "all");
    await page.click(".project");
    await page.click("#detail .primary");
    await page.waitForSelector(".badge.on", { state: "attached" });
    await page.click("#detail .primary");
    await page.waitForSelector(".badge:not(.on)", { state: "attached" });
    await page.click("#close");
    await page.click('nav [data-view="settings"]');
    await page.click("#roots .row button");
    await page.waitForSelector("#roots .row", { state: "detached" });
    console.log("Dashboard smoke passed");
  } finally {
    if (browser) await browser.close();
    server.kill("SIGTERM");
    await new Promise((resolve) => server.once("exit", resolve));
    fs.rmSync(directory, { recursive: true, force: true });
  }
}
main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
