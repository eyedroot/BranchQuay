const { chromium } = require("playwright-core");
const assert = require("node:assert/strict"),
  fs = require("node:fs"),
  os = require("node:os"),
  path = require("node:path"),
  http = require("node:http"),
  { spawn } = require("node:child_process");
async function listen(server) {
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return server.address().port;
}
async function main() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "flow-"));
  const backend = http.createServer((req, res) => {
    req.resume();
    res.writeHead(req.url.includes("missing") ? 404 : 200, {
      "Content-Type": "application/json",
      "Set-Cookie": "prefs=hidden-value",
    });
    res.end(
      JSON.stringify({
        ok: true,
        items: [{ id: 12, name: "Demo" }],
        password: "hidden-value",
      }),
    );
  });
  const upstream = await listen(backend);
  const socket = http.createServer(),
    port = await listen(socket);
  socket.close();
  const server = spawn(
    "target/debug/branchquay",
    ["serve", "--http", "--port", String(port)],
    { env: { ...process.env, BRANCHQUAY_HOME: path.join(root, "config") } },
  );
  let browser;
  try {
    const config = ["web", "api", "storage", "worker"]
      .map(
        (name, i) => `[services.${name}]
domain="${name}.localhost"
runtime="external"
framework="${["Next.js", "FastAPI", "Supabase", "Redis"][i]}"
port=${upstream}
depends_on=${JSON.stringify([["api"], ["storage", "worker"], [], []][i])}
`,
      )
      .join("\n");
    fs.writeFileSync(path.join(root, "branchquay.toml"), config);
    const base = "http://127.0.0.1:" + port;
    const api = async (name, data) => {
      const r = await fetch(
        base + "/api/" + name,
        data
          ? {
              method: "POST",
              body: JSON.stringify(data),
              headers: { "X-BranchQuay": "1" },
            }
          : {},
      );
      assert.ok(r.ok);
      return r.json();
    };
    browser = await chromium.launch({ channel: "chrome" });
    const page = await browser.newPage({
      locale: "ko-KR",
      viewport: { width: 1280, height: 790 },
    });
    page.setDefaultTimeout(6500);
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("dialog", (d) => d.accept());
    await api("add", { path: root, depth: 0 });
    const state = await api("state");
    for (const { id } of state.projects) await api("trust", { id });
    await page.goto(base);
    await page.click("[data-view=activity]");
    await page.click("#capture");
    await page.waitForSelector("#capture[aria-pressed=true]");
    const send = (to, endpoint, from, method = "GET") =>
      new Promise((resolve, reject) => {
        const request = http.request(
          {
            hostname: "127.0.0.1",
            port: port + 1,
            path: endpoint,
            method,
            headers: {
              Host: to + ".localhost:" + (port + 1),
              "Sec-Fetch-Mode": "cors",
              "Content-Type": "application/json",
              Cookie: "session=hidden-value",
              ...(from
                ? { Origin: "http://" + from + ".localhost:" + (port + 1) }
                : {}),
            },
          },
          (response) => {
            response.resume();
            response.on("end", resolve);
          },
        );
        request.on("error", reject);
        request.end(
          method === "POST"
            ? JSON.stringify({ title: "Launch", token: "hidden-value" })
            : undefined,
        );
      });
    await send("web", "/");
    await send("api", "/api/projects", "web");
    await send("storage", "/rest/v1/items", "api");
    await send("api", "/api/missing", "web");
    await send("api", "/api/projects/12?mode=preview", "web", "POST");
    await page.waitForSelector("#events .row:nth-child(5)");
    assert.equal(await page.locator(".wire.observed").count(), 3);
    assert.equal(await page.locator(".wire:not(.observed)").count(), 1);
    const preview = async (name) => {
      if (process.env.PREVIEW)
        await page.screenshot({
          path: path.join(process.env.PREVIEW, name + ".png"),
        });
    };
    await preview("Flow");
    const initial = await page.locator("#network").boundingBox();
    await page.click("#zoom");
    assert.ok(
      (await page.locator("#network").boundingBox()).width > initial.width,
    );
    await page.click("#fit");
    await page.click("#events .row");
    await page.waitForSelector(".inspector-table");
    await preview("General");
    for (const [i, match] of [
      "preview",
      "content-type",
      "redacted",
      "Launch",
      "Demo",
    ].entries()) {
      await page.locator(".inspector-tab").nth(i).click();
      const content = await page.innerText(".inspector-content");
      assert.ok(content.includes(match), match);
      assert.ok(!content.includes("hidden-value"));
    }
    await page.emulateMedia({ colorScheme: "dark" });
    await preview("Details");
    await page.click(".inspector-close");
    await page.selectOption("#result", "errors");
    assert.equal(await page.locator("#events .row").count(), 1);
    await page.selectOption("#result", "all");
    await send("missing", "/not-running");
    const missing = page.locator("#events .row").filter({ hasText: "missing.localhost" });
    await missing.first().waitFor();
    assert.equal(await missing.count(), 1);
    assert.ok(!((await missing.innerText()).includes("unrouted:")));
    const missingNode = page.locator(".service.failed-target").filter({
      hasText: "미등록 사이트",
    });
    await missingNode.waitFor();
    assert.ok((await missingNode.locator(".failed-host").textContent()).includes("missing.localhost"));
    await missing.click();
    await page.waitForSelector(".inspector-table");
    const detail = await page.innerText(".inspector-content");
    assert.ok(detail.includes("등록된 사이트 없음") && detail.includes("missing.localhost"));
    assert.ok(!detail.includes("hidden-value"));
    await page.click(".inspector-close");
    await page.locator(".service").filter({ hasText: "FastAPI" }).click();
    assert.equal(await page.locator("#events .row").count(), 4);
    await page.click("#selection");
    await page.click("#clear");
    await page.waitForSelector("#events p");
    assert.equal((await api("state")).events.length, 0);
    assert.deepEqual(errors, []);
    console.log(
      "Flow, destination filter, errors, five inspector tabs, masking and clear passed",
    );
  } finally {
    if (browser) await browser.close();
    server.kill("SIGTERM");
    backend.close();
    if (server.exitCode === null)
      await new Promise((r) => server.once("exit", r));
    fs.rmSync(root, { recursive: true, force: true });
  }
}
main().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
