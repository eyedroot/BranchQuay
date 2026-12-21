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
    fs.writeFileSync(path.join(project, "artisan"), "");
    fs.writeFileSync(path.join(project, "Dockerfile"), "FROM php:8.2-cli");
    await page.fill('#add-form [name="path"]', project);
    await page.click("#add-form .primary");
    await page.waitForSelector("#roots .row");
    await page.click('nav [data-view="projects"]');
    await page.click(".project");
    await page.waitForSelector('#detail:has-text("php:8.2-cli")');
    await page.selectOption("#project-runtime", "process");
    await page.waitForFunction(async () => {
      const data = await (await fetch("/api/state")).json();
      return data.projects[0]?.runtime === "process";
    });
    await page.waitForSelector('#detail:has-text("로컬 프로세스")');
    await page.selectOption("#project-runtime", "");
    await page.waitForSelector('#detail:has-text("php:8.2-cli")');
    await page.click("#close");
    await page.click('nav [data-view="services"]');
    await page.waitForSelector("#docker-engine");
    assert.equal(await page.inputValue("#docker-engine"), "auto");
    const active = await page.evaluate(async () => (await (await fetch("/api/engine")).json()).id);
    await page.selectOption("#docker-engine", active);
    await page.waitForFunction(async () => !(await (await fetch("/api/engine")).json()).automatic);
    await page.waitForFunction((value) => document.querySelector("#docker-engine")?.value === value, active);
    await page.selectOption("#docker-engine", "auto");
    await page.waitForFunction(async () => (await (await fetch("/api/engine")).json()).automatic);
    await page.click('nav [data-view="projects"]');
    const preset = { cpu: 2, memory: 3 };
    await page.route("**/api/services", async (route) => {
      const data = await (await route.fetch()).json();
      data.docker = false;
      Object.assign(data.engine, {
        can_start: true, can_configure: true, limits: null, presets: [preset],
      });
      await route.fulfill({ json: data });
    });
    await page.route("**/api/engine/start", (route) => route.fulfill({ json: {} }));
    await page.click('nav [data-view="services"]');
    const limits = page.getByLabel("Colima 리소스 설정");
    await limits.waitFor();
    assert.equal(await limits.locator("option").count(), 2);
    await limits.selectOption({ label: "2 CPU / 3 GiB" });
    const launch = page.waitForRequest("**/api/engine/start");
    await page.getByRole("button", { name: "엔진 시작" }).click();
    assert.deepEqual((await launch).postDataJSON(), preset);
    console.log("Dashboard smoke, runtime selector and engine switching passed");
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
