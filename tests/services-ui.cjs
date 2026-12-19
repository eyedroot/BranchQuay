const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const net = require("node:net");
const { spawn, execFileSync } = require("node:child_process");

async function main() {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "services-test-"));
  const listener = net.createServer();
  await new Promise((r) => listener.listen(0, "127.0.0.1", r));
  const port = listener.address().port;
  await new Promise((r) => listener.close(r));
  const server = spawn(
    "target/debug/branchquay",
    ["serve", "--http", "--port", String(port)],
    { env: { ...process.env, BRANCHQUAY_HOME: home } },
  );
  const url = "http://127.0.0.1:" + port;
  let browser;
  const docker = (...args) =>
    execFileSync("docker", args, {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
  try {
    browser = await chromium.launch({ channel: "chrome" });
    const page = await browser.newPage({
      locale: "ko-KR",
      viewport: { width: 1140, height: 785 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("dialog", (d) => d.accept());
    page.setDefaultTimeout(20000);
    for (let i = 0; i < 60; i++) {
      try {
        if ((await fetch(url)).ok) break;
      } catch {}
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    await page.goto(url);
    await page.click('[data-view="services"]');
    const screenshot = async (name) => {
      if (process.env.PREVIEW)
        await page.screenshot({
          path: path.join(process.env.PREVIEW, name + ".png"),
        });
    };
    const card = (text) =>
      page.locator(".service-card").filter({ hasText: text }).first();
    const add = async (title, name) => {
      await page.click(".services-header .primary:enabled");
      await page.waitForSelector(".service-catalog-item");
      assert.equal(await page.locator(".service-catalog-item").count(), 10);
      if (title === "PostgreSQL") await screenshot("Catalog");
      await page.fill(".service-search", title);
      await page
        .locator(".service-catalog-item")
        .filter({ hasText: title })
        .first()
        .click();
      await page.locator('.service-form input[type="text"]').fill(name);
      if (title === "Redis") await screenshot("Configure");
      await page.click(".service-form .primary");
      await card(name).locator(".running").waitFor();
    };
    await add("PostgreSQL", "studio-db");
    await add("Redis", "studio-cache");
    await page.emulateMedia({ colorScheme: "dark" });
    await screenshot("Services");
    await card("studio-cache").click();
    await page.click(".service-reveal");
    await page.waitForSelector(".service-secret");
    assert.ok((await page.locator(".service-secret").count()) >= 2);
    await page.locator(".service-credentials > button").click();
    assert.equal(await page.locator(".service-secret").count(), 0);
    await page.click(".service-dialog .primary");
    await card("studio-cache").locator(".stopped").waitFor();
    await card("studio-cache").click();
    await page.click(".service-dialog .primary");
    await card("studio-cache").locator(".running").waitFor();
    await card("studio-db").click();
    await page.click(".service-destructive");
    await page.waitForSelector(".service-archive-row");
    await page.click(".service-archive-row button");
    await card("studio-db").locator(".running").waitFor();
    assert.deepEqual(errors, []);
    console.log(
      "Service catalog, create, credentials, stop, start, archive and restore passed",
    );
  } finally {
    if (browser) await browser.close();
    if (server.exitCode === null) {
      server.kill("SIGTERM");
      await new Promise((r) => server.once("exit", r));
    }
    const file = path.join(home, "instances.json");
    if (fs.existsSync(file)) {
      for (const { id } of JSON.parse(fs.readFileSync(file, "utf8"))) {
        assert.match(id, /^[0-9a-f]{40}$/);
        const label = "label=io.branchquay.instance=" + id;
        for (const cid of docker("ps", "-aq", "--filter", label)
          .split(/\s+/)
          .filter(Boolean)) {
          docker("stop", cid);
          docker("rm", cid);
        }
        for (const kind of ["volume", "network"]) {
          const ids = docker(kind, "ls", "--filter", label, "-q")
            .split(/\s+/)
            .filter(Boolean);
          for (const rid of ids) docker(kind, "rm", rid);
        }
      }
    }
    fs.rmSync(home, { recursive: true, force: true });
  }
}
main().catch((e) => {
  console.error(e.message);
  process.exitCode = 1;
});
