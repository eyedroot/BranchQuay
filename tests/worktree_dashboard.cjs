const assert = require("node:assert/strict");
const { execFileSync, spawn } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { chromium } = require("playwright-core");

async function main() {
  const port = Number(process.env.BRANCHQUAY_TEST_PORT || 49363);
  const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "dashboard-route-")));
  const app = path.join(root, "studio"), other = path.join(root, "preview");
  const home = path.join(root, "profile");
  const base = "http://127.0.0.1:" + port;
  const git = (...args) => execFileSync("git", ["-C", app, "-c", "user.name=Fixture",
    "-c", "user.email=fixture@example.invalid", ...args]);
  const api = async (key, data) => {
    const response = await fetch(base + "/api/" + key, data && {
      method: "POST", body: JSON.stringify(data), headers: { "X-BranchQuay": "1" },
    });
    assert.equal(response.status, 200);
    return response.json();
  };
  let server, browser;
  try {
    fs.mkdirSync(app);
    git("init", "-qb", "main");
    fs.writeFileSync(path.join(app, "index.html"), "original");
    git("add", "index.html");
    git("commit", "-qm", "fixture");
    git("worktree", "add", "-qb", "feature/workspace", other);
    fs.writeFileSync(path.join(other, "index.html"), "switched");
    // The old browser validators must not select a response from another checkout.
    const modified = new Date("2024-01-01T00:00:00Z");
    for (const site of [app, other]) fs.utimesSync(path.join(site, "index.html"), modified, modified);
    server = spawn("target/debug/branchquay", ["serve", "--http", "--port", String(port)],
      { env: { ...process.env, BRANCHQUAY_HOME: home } });
    browser = await chromium.launch(process.env.CHROME_PATH
      ? { executablePath: process.env.CHROME_PATH } : { channel: "chrome" });
    assert.equal(server.exitCode, null);
    assert.ok(fs.existsSync(home));
    await api("add", { path: app, depth: 0 });
    const { projects } = await api("state");
    const owner = projects.find(p => p.branch === "main");
    const target = projects.find(p => p.branch === "feature/workspace");
    for (const { id } of projects) await api("trust", { id });
    const page = await browser.newPage({ locale: "ko-KR" });
    page.setDefaultTimeout(9000);
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    const client = await browser.newPage();
    const visit = async () => {
      const response = await client.goto(owner.url);
      assert.equal(response.status(), 200);
      assert.equal(new URL(response.url()).host, new URL(owner.url).host);
      return (await client.locator("body").innerText()).trim();
    };
    assert.equal(await visit(), "original");
    await page.goto(base);
    await page.click('[data-view="activity"]');
    await page.locator("g.service").filter({ hasText: "studio" }).click();
    await page.click("#route-open");
    const picker = page.locator("#worktree-route");
    const apply = page.locator("#route-apply");
    await picker.selectOption(target.id);
    page.once("dialog", dialog => dialog.dismiss());
    await apply.click();
    assert.equal(await visit(), "original");
    const accepted = [];
    page.on("dialog", dialog => {
      accepted.push(dialog.message());
      return dialog.accept();
    });
    await apply.click();
    await page.waitForSelector("#route-reset");
    assert.equal(await visit(), "switched");
    assert.equal(accepted.length, 1);
    assert.ok(accepted[0].includes(owner.domain) && accepted[0].includes(target.branch));
    const after = (await api("state")).projects;
    assert.ok(after.find(p => p.id === target.id).running);
    assert.equal(after.find(p => p.id === owner.id).running, false);
    await page.click('[data-id="' + target.id + '"]');
    await page.click("#route-reset");
    await page.locator("#route-reset").waitFor({ state: "detached" });
    assert.equal(await visit(), "original");
    assert.equal(accepted.length, 2);
    assert.deepEqual(errors, []);
    console.log("Dashboard graph opens the receiving worktree, cancel, switch and restore passed");
  } finally {
    if (browser) await browser.close();
    if (server && server.exitCode === null) {
      const exited = once(server, "exit");
      server.kill("SIGTERM");
      await exited;
    }
    fs.rmSync(root, { recursive: true, force: true });
  }
}
main().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
