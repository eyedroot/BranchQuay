const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const http = require("node:http");
const { spawn } = require("node:child_process");

async function listen(server) {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return server.address().port;
}

async function main() {
  const dist =
    process.env.SWAGGER_UI_DIST ||
    path.dirname(require.resolve("swagger-ui-dist/swagger-ui-bundle.js"));
  const bundle = fs.readFileSync(path.join(dist, "swagger-ui-bundle.js"));
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "swagger-ui-"));
  const requests = [];
  const fixture = http.createServer((req, res) => {
    if (req.url === "/") {
      res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
      res.end(
        '<meta charset="utf-8"><div id="swagger-ui"></div><script src="/swagger-ui-bundle.js"></script><script>SwaggerUIBundle({url:"/custom/definition",dom_id:"#swagger-ui",validatorUrl:null})</script>'
      );
    } else if (req.url === "/swagger-ui-bundle.js") {
      res.writeHead(200, {
        "Content-Type": "application/javascript; charset=utf-8",
        "Content-Length": bundle.length,
      });
      res.end(bundle);
    } else if (req.url === "/custom/definition") {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          openapi: "3.0.3",
          info: { title: "Example", version: "1" },
          servers: [{ url: "https://remote.invalid/v1" }],
          paths: {
            "/echo": {
              get: {
                parameters: [
                  { name: "message", in: "query", schema: { type: "string" } },
                ],
                responses: { 200: { description: "OK" } },
              },
            },
          },
        })
      );
    } else if (req.url.startsWith("/v1/echo")) {
      requests.push(req.url);
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          reply: new URL(req.url, "http://localhost").searchParams.get(
            "message"
          ),
        })
      );
    } else {
      res.writeHead(404);
      res.end();
    }
  });
  let server, browser;
  try {
    const upstream = await listen(fixture);
    const reservation = http.createServer();
    const port = await listen(reservation);
    await new Promise((resolve) => reservation.close(resolve));
    fs.writeFileSync(
      path.join(root, "branchquay.toml"),
      `[services.example]\ndomain="example.localhost"\nruntime="external"\nport=${upstream}\n`
    );
    server = spawn(
      "target/debug/branchquay",
      ["serve", "--http", "--port", String(port)],
      {
        env: { ...process.env, BRANCHQUAY_HOME: path.join(root, "config") },
        stdio: "ignore",
      }
    );
    const base = `http://127.0.0.1:${port}`;
    const api = async (name, body) => {
      const response = await fetch(
        `${base}/api/${name}`,
        body === undefined
          ? {}
          : {
              method: "POST",
              headers: {
                "X-BranchQuay": "1",
                "Content-Type": "application/json",
              },
              body: JSON.stringify(body),
            }
      );
      assert.equal(response.status, 200);
      return response.json();
    };
    for (let i = 0; ; i++) {
      try {
        await api("state");
        break;
      } catch (error) {
        if (i === 99 || server.exitCode !== null) throw error;
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
    }
    await api("add", { path: root, depth: 0 });
    const project = (await api("state")).projects.find(
      (item) => item.name === "example"
    );
    assert.ok(project);
    await api("trust", { id: project.id });
    browser = await chromium.launch(
      process.env.CHROME_PATH
        ? { executablePath: process.env.CHROME_PATH }
        : { channel: "chrome" }
    );
    const page = await browser.newPage();
    const external = [];
    await page.route("**/*", async (route) => {
      const url = new URL(route.request().url());
      if (
        url.hostname !== "example.localhost" ||
        url.port !== String(port + 1)
      ) {
        external.push(url.href);
        await route.abort();
      } else await route.continue();
    });
    await page.goto(`http://example.localhost:${port + 1}/`);
    await page.locator(".opblock-summary-control").click();
    page.setDefaultTimeout(5000);
    await page.locator(".try-out__btn").click();
    await page.locator(".parameters input").fill("hello world");
    await page.locator(".execute").click();
    await page
      .locator(".live-responses-table")
      .getByText("hello world", { exact: false })
      .first()
      .waitFor();
    assert.deepEqual(
      requests.map((value) =>
        new URL(value, "http://localhost").searchParams.get("message")
      ),
      ["hello world"]
    );
    assert.equal(new URL(requests[0], "http://localhost").pathname, "/v1/echo");
    const event = (await api("state")).events.find(
      (item) => item.method === "GET" && item.path === "/v1/echo"
    );
    assert.ok(event);
    assert.equal(event.from, "Browser");
    assert.equal(event.to, project.id);
    assert.equal(event.status, 200);
    assert.equal(event.complete, true);
    assert.ok(event.request_bytes === 0 && event.response_bytes > 0);
    assert.deepEqual(external, []);
    console.log(
      "Swagger UI Try it out routed through the proxy and recorded traffic"
    );
  } finally {
    if (browser) await browser.close();
    if (server && server.exitCode === null) {
      server.kill("SIGTERM");
      await new Promise((resolve) => server.once("exit", resolve));
    }
    await new Promise((resolve) => fixture.close(resolve));
    fs.rmSync(root, { recursive: true, force: true });
  }
}
main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
