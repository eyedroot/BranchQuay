const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const path = require("node:path");
async function main() {
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  try {
    const page = await browser.newPage({
      locale: "ko-KR",
      viewport: { width: 1120, height: 700 },
    });
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.clock.install();
    let reads = 0,
      logs = 0;
    const projects = ["web", "api", "supabase", "worker", "docs"].map(
      (name, i) => ({
        name,
        id: name,
        path: "~/Projects/Studio/" + name,
        branch: i === 3 ? "feature/jobs" : "main",
        framework: [
          "Next.js",
          "FastAPI",
          "Supabase",
          "Docker Compose",
          "Astro",
        ][i],
        runtime: ["process", "process", "supabase", "compose", "process"][i],
        trusted: true,
        running: i < 3,
        command: i === 0 ? ["pnpm", "dev"] : [],
        depends_on: i === 0 ? ["api"] : [],
        requests: [26, 15, 4, 0, 0][i],
        domain: name + ".localhost",
        url: "https://" + name + ".localhost:47832",
      }),
    );
    const state = {
      projects,
      roots: [{ path: "~/Projects/Studio", depth: 2 }],
      events: [],
    };
    await page.route("http://127.0.0.1:47831/**", async (route) => {
      const url = new URL(route.request().url());
      if (url.pathname === "/app.js") {
        await page.waitForFunction(() => typeof traffic !== "undefined");
        await page.evaluate(
          () =>
            new Promise((done) =>
              requestAnimationFrame(() => requestAnimationFrame(done)),
            ),
        );
      }
      if (url.pathname === "/api/state") {
        reads++;
        return route.fulfill({ json: state });
      }
      if (url.pathname.startsWith("/api/traffic/")) {
        const id = Number(url.pathname.split("/").pop());
        return route.fulfill({ json: state.events.find((e) => e.id === id) });
      }
      if (url.pathname.startsWith("/api/logs/")) {
        logs++;
        return route.fulfill({
          json: { logs: "Ready in 840 ms\nGET / 200 · 18 ms" },
        });
      }
      const file = {
        "/": "ui/index.html",
        "/traffic.js": "ui/traffic.js",
        "/traffic.css": "ui/traffic.css",
        "/inspector.js": "ui/inspector.js",
        "/inspector.css": "ui/inspector.css",
        "/services.js": "ui/services.js",
        "/services.css": "ui/services.css",
        "/app.js": "ui/app.js",
        "/style.css": "ui/style.css",
        "/icon.png": "desktop/icons/icon.png",
      }[url.pathname];
      return file ? route.fulfill({ path: path.resolve(file) }) : route.abort();
    });
    await page.goto("http://127.0.0.1:47831/");
    assert.deepEqual(errors, []);
    await page.click(".project");
    await page.waitForFunction(() =>
      document.querySelector("pre")?.textContent.includes("Ready"),
    );
    const screenshot = async (name) => {
      if (process.env.PREVIEW)
        await page.screenshot({
          path: path.join(process.env.PREVIEW, name + ".png"),
        });
    };
    await screenshot("Light");
    await page.emulateMedia({ colorScheme: "dark" });
    await screenshot("Dark");
    await page.evaluate(() => {
      window.edits = 0;
      new MutationObserver((list) => (window.edits += list.length)).observe(
        document.body,
        {
          childList: true,
          subtree: true,
          attributes: true,
          characterData: true,
        },
      );
    });
    const baseline = reads;
    await page.clock.fastForward(5100);
    await page.waitForTimeout(100);
    assert.ok(reads > baseline);
    assert.equal(await page.evaluate(() => window.edits), 0);
    const before = [reads, logs];
    await page.evaluate(() => {
      Object.defineProperty(document, "hidden", {
        value: true,
        configurable: true,
      });
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await page.clock.fastForward(60000);
    await page.waitForTimeout(100);
    assert.deepEqual([reads, logs], before);
    assert.equal(await page.evaluate(() => window.edits), 0);
    await page.evaluate(() => {
      delete document.hidden;
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await page.waitForTimeout(150);
    assert.deepEqual([reads, logs], [before[0] + 1, before[1] + 1]);
    assert.equal(await page.evaluate(() => window.edits), 0);
    await page.evaluate(() => {
      Object.defineProperty(document, "hasFocus", {
        value: () => false,
        configurable: true,
      });
      window.dispatchEvent(new Event("blur"));
    });
    const inactive = [reads, logs];
    await page.clock.fastForward(60000);
    await page.waitForTimeout(100);
    assert.deepEqual([reads, logs], inactive);
    await page.evaluate(() => {
      delete document.hasFocus;
      window.dispatchEvent(new Event("focus"));
    });
    await page.waitForTimeout(150);
    assert.deepEqual([reads, logs], [inactive[0] + 1, inactive[1] + 1]);
    const row = await page.$(".project");
    projects[1].running = false;
    await page.clock.fastForward(5100);
    await page.waitForSelector(".project:nth-child(2) .badge:not(.on)");
    assert.ok(
      await row.evaluate((node) => node === document.querySelector(".project")),
    );
    await page.click("[data-view=activity]");
    state.events = Array.from({ length: 80 }, (_, i) => ({
      id: i + 1,
      at: Date.now(),
      from: "Browser",
      to: "api",
      status: 200 + i,
    }));
    await page.clock.fastForward(5100);
    await page.waitForSelector("#events .row");
    assert.equal(await page.locator("#events .row").count(), 30);
    const event = await page.$("#events .row");
    const edge = await page.$(".wire.observed");
    assert.ok(edge);
    await page.evaluate(() => {
      Object.defineProperty(document, "hidden", {
        value: true,
        configurable: true,
      });
      document.dispatchEvent(new Event("visibilitychange"));
    });
    const frozen = reads;
    assert.equal(await page.locator("#network .pulse").count(), 0);
    await page.clock.fastForward(60000);
    await page.waitForTimeout(100);
    assert.equal(reads, frozen);
    await page.evaluate(() => {
      delete document.hidden;
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await page.waitForTimeout(150);
    assert.equal(reads, frozen + 1);
    state.events[0].status = 404;
    await page.clock.fastForward(5100);
    await page.waitForFunction(() =>
      document.querySelector("#events .row").textContent.includes("404"),
    );
    assert.ok(
      await event.evaluate((n) => n === document.querySelector("#events .row")),
    );
    assert.ok(
      await edge.evaluate(
        (n) => n === document.querySelector(".wire.observed"),
      ),
    );
    state.tracking = { status: "active", message: "" };
    state.containers = [
      {
        id: "container:123",
        name: "worker",
        project: "web",
        ips: ["172.18.0.4"],
      },
    ];
    state.events.unshift({
      id: 81,
      kind: "tcp",
      at: Date.now(),
      from: "container:123",
      to: "db:192.0.2.13:5432",
      source_name: "worker",
      target_name: "192.0.2.13:5432",
      source_project: "web",
      target_project: "",
      source_ip: "172.18.0.4",
      target_ip: "192.0.2.13",
      port: 5432,
      source_port: 12345,
      protocol: "PostgreSQL",
      method: "TCP",
      state: "established",
      complete: true,
    });
    state.events.pop();
    await page.clock.fastForward(5100);
    await page.waitForSelector(".wire.direct");
    await page.selectOption("#result", "database");
    assert.equal(await page.locator("#events .row").count(), 1);
    await page.click("#events .direct");
    await page.waitForSelector(".inspector-table");
    const info = await page.innerText("#inspector");
    assert.ok(
      info.includes("PostgreSQL") &&
        info.includes("192.0.2.13") &&
        info.includes("12345"),
    );
    assert.equal(await page.locator(".inspector-tab").count(), 0);
    await page.click(".inspector-close");
    await page.selectOption("#result", "http");
    assert.equal(await page.locator("#events .direct").count(), 0);
    await page.click("[data-view=settings]");
    await page.setViewportSize({ width: 680, height: 520 });
    assert.ok(
      await page.evaluate(
        () =>
          document.querySelector("#settings-view").scrollWidth <=
          document.querySelector("#settings-view").clientWidth,
      ),
    );
    assert.deepEqual(errors, []);
    console.log(
      "Delayed startup, unchanged DOM, hidden polling, single resume, row reuse and compact layout passed",
    );
  } finally {
    await browser.close();
  }
}
main().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
