# BranchQuay

BranchQuay is a local macOS development environment manager. It discovers apps and Git worktrees in folders you choose, runs trusted services on demand and gives each site a local address. This is a development preview.

## Quick start

Install Rust through rustup and the Xcode command line tools. The desktop project pins its Rust toolchain in `desktop/rust-toolchain.toml` and its [Rune](https://github.com/anomalyco/rune) revision in `desktop/Cargo.toml`. The first build downloads both. Install the runtimes and package dependencies your projects need separately. Docker and the Supabase CLI are optional.

```sh
cargo build --locked
scripts/build-app.sh --debug
open target/debug/BranchQuay.app
```

Run `scripts/build-app.sh` for the locally signed release build in `target/release/BranchQuay.app`. Use `CARGO_BUILD_JOBS=2` to limit build concurrency on smaller machines.

The desktop window renders with Rune and Metal. It sends commands directly to the Rust engine, which also serves the CLI, MCP client and optional browser dashboard. The visible workspace receives traffic while another app has focus. Minimizing, hiding or fully covering the window pauses graph updates. Log reads pause on focus loss. Routing and connection tracking continue. Quitting stops project runtimes managed by this process and their tracking helpers. Standalone service instances retain their own lifecycle.

The browser dashboard remains available at http://127.0.0.1:47831 while the app runs. For a browser-only session, quit the app first, run `target/debug/branchquay serve` and visit the same address. Run one server at a time. The dashboard uses plain HTTP on loopback. Project traffic uses HTTPS on the next port. To try plain HTTP for projects, use `branchquay serve --http`. To move both listeners use `--port 48000` on the server and each CLI command.

1. Click **+** in the sidebar or press **⌘O**. Choose a project folder in Finder and review the repositories, worktrees and apps. Use **Find more folders** to search one level deeper. **Add folder** registers the folder without starting its apps or granting trust. Use **Settings → Folders → Edit** to change an existing scan or **Enter path manually** to set an exact path and depth. Depth 0 checks just the selected directory and linked Git worktrees. Scans repeat every 15 seconds and skip hidden folders and common build directories.
2. Select a site in the sidebar. Its controls appear beside the request list, below the graph. Select a dependency in the site panel to inspect it separately. Click the play button to review the selected site's commands and dependencies. Review the checkout and trust each dependency first. **Trust only** leaves the site stopped. **Trust and start** runs it. Trust permits execution as your account, including future edits at that path. A change to detected launch settings requires another review.
3. Open the address in the site panel using a browser that resolves subdomains of localhost. BranchQuay generates a local certificate authority in `~/.config/branchquay` and leaves your system trust store unchanged. Test a URL using `curl --cacert ~/.config/branchquay/ca.pem URL`. Keep `ca.key` private. A request can start a trusted site and its dependencies.
4. Click the stop button before moving folders or editing stack definitions. Automatic stop defaults to 20 minutes. Use the toolbar timer to override the default or choose a timeout in the site panel. Click the timer beside a site to keep it running. Click again to return to the default. Active dependents keep their dependencies running.

Set `BRANCHQUAY_HOME` to an absolute directory for a separate profile. Set `BRANCHQUAY_PORT` to change the desktop server port and the next port used for HTTPS. Use a distinct profile and two free ports for each simultaneous desktop session.

## Desktop workspace

The sidebar groups Git checkouts by repository. A single app appears under its branch. Expand a multi-app checkout to choose an app. Starting or stopping an app leaves it in place. Use **Running** to filter by status or select a site and click the star to add it to **Favorites**. Trust and execution are separate for each checkout. Search by name, branch, framework, path or domain.

Use **Traffic** to see the graph and requests together, **Requests** for a full-height request list and **Logs** for the selected site or service. Click a node or arrow to filter the list. Select a request to inspect it and highlight its route. Select the same row again to return to the site.

Drag a divider to resize the sidebar, request list or detail panel. Double-click a divider to reset it. Drag the settings title area to move the dialog and its bottom-right corner to resize it. Appearance settings include system, light, dark and seven additional themes, two font settings, text size, compact rows, motion and language. BranchQuay saves the normal window bounds, panel sizes and preferences in the profile.

The status bar shows CPU and resident memory for the app and its child processes. The history covers up to an hour of the current session, excluding the Docker VM and other system processes. The app collects these samples only when the workspace or resource panel is active. Logs refresh while the Logs view has focus.

### Desktop shortcuts

| Keys | Action |
|---|---|
| ⌘K | Search recent, running and stopped sites or services. Type `>` to list commands. |
| ↑ / ↓, Return, ⌘Return | In the site picker, move, reveal a site, or open a trusted URL in a browser. |
| ⌘B | Collapse or expand the sidebar. |
| ⌘, / ⌘O | Open settings or choose a folder. |
| ⇧⌘M | View CPU and memory. |
| ⌘+ / ⌘− / ⌘0 | Increase, decrease or reset text size. |
| ⌘1 / ⌘2 / ⌘3 | Show Traffic, Requests or Logs. |
| ⌘R | Refresh the current view. |
| ⌘F | Search the request list in Traffic or Requests. |
| ⌘F / ⌘G / ⇧⌘G / ⌘S | In the environment editor, find, move to the next or previous match, or save. |
| Escape | Dismiss the current prompt, inspector or selection. |
| ⌘W / ⌘Q | Close the dialog or main window, or quit the app. |

Use **Settings → Keyboard shortcuts** to reassign the site picker, settings, resource panel and sidebar shortcuts.

### Environment files

Select **.env** on a trusted site. Choose `.env.local` or `.env` to edit, or `.env.example` to view the template. Click **Show** to reveal values. The editor hides them when the window loses focus. Closing with unsaved changes requires confirmation. Saving checks for changes on disk and refuses symlinks and files over 1 MiB. These file operations are available only inside the desktop app.

Each runtime controls the files it loads and their precedence. Saving does not inject values or restart a process. Restart the site or worker explicitly if its runtime requires that. Keep personal settings out of version control.

## Local services

Open **Manage services** at the bottom of the sidebar. If you already have instances, click **+** in the list. Select a preset and image version, name the instance and choose a port. Select a registered instance directly in the sidebar to start, stop or inspect its logs. A port of 0 assigns an available local port. The app pulls the selected image if it is missing. Each instance gets its own Docker network. Published ports bind to 127.0.0.1 only. No project or Compose file is required.

| Preset | Container port | Storage |
| --- | --- | --- |
| PostgreSQL | 5432 | Named volume, with separate mount conventions for versions 17 and 18 |
| Redis and Valkey | 6379 | Named volume with append-only persistence |
| MySQL and MariaDB | 3306 | Named volume |
| MongoDB | 27017 | Named database volume |
| ClickHouse | 8123 | Named volume |
| Memcached | 11211 | Temporary, contents lost on stop |
| RabbitMQ | 5672 plus management on 15672 | Named volume and stable hostname |
| Mailpit | SMTP on 1025 plus web UI on 8025 | Named volume |

Open **Settings → Docker** to check the last reported connection state and reach service management. **Settings → Installation** checks whether common runtime executables are present on the app’s search path. This check does not run them or validate their versions.

The instance screen shows the assigned host port, container address and network. **Show credentials** reveals the generated password for authenticated services. Memcached and Mailpit have no credentials. Development credentials are stored in the owner-only `instances.json` inside the configuration directory. Anyone with access to that file, the local API or the Docker daemon may be able to read credentials. Do not reuse production credentials.

**Running** is Docker process state. A database can still be initializing. Instances started from Services keep running until you stop them, even after the app exits. Stop and start retain the same container. Archive removes the container while retaining its volume and credentials. Restore recreates the container from the same image tag and volume. Keep using the same Docker context. If a volume is absent, restoration fails instead of silently initializing an empty database.

To connect from a Compose service, attach it to the network shown in the instance details. For example, for a Redis instance named `studio-cache`, set `CACHE_NETWORK` to the network name and use `studio-cache:6379` with its generated password. Merge the following into your Compose file, keeping your existing networks.

```yaml
services:
  web:
    networks: [default, cache]
networks:
  cache:
    external: true
    name: ${CACHE_NETWORK}
```

## Execution settings

Open **Settings → Docker** to choose a local engine. **Automatic** follows the current local Docker context at startup and can discover Colima, OrbStack and Docker Desktop. Only local Unix sockets are listed. BranchQuay pins its Docker commands to the selected socket, including builds, Compose, standalone services, logs and TCP observers. It does not run `docker context use`.

Each engine has its own images, volumes and service registry. Stop managed Docker projects and services before switching. Changing engines clears trust for Docker projects. Switching back restores access to the previous registry. BranchQuay can start an installed engine. CPU and memory presets apply when starting a stopped default Colima profile. On macOS, new allocations are capped at the available CPU count and 75% of physical memory, up to 32 CPUs and 64 GiB. Starting with existing settings leaves the allocation unchanged. To change a running VM, stop it separately after checking other workloads. The displayed memory is what the Docker daemon reports.

Select a stopped project to change its runtime. This choice belongs to the checkout and persists in the local profile. Choosing **Automatic** restores detection. Changing this setting revokes trust. Explicit services in `branchquay.toml` take precedence over automatic detection and do not have a runtime menu.

```sh
branchquay engine
branchquay engine use colima
branchquay engine use auto
branchquay runtime PROJECT_ID auto
```

### PHP projects

For an app with `artisan` and a Dockerfile whose final stage inherits the official PHP image, **Automatic** selects **Docker · Laravel**. Review the base image and command before starting. BranchQuay builds a development image from the PHP stages, keeps extension and PHP configuration steps, and skips application copies, Composer installation and production startup commands. On ARM64, it can omit a separate Alpine glibc locale installation for x86. The checkout must already contain `vendor/autoload.php`. A failed build never switches to the host PHP interpreter.

The project mounts read-only with writable `storage` and `bootstrap/cache` directories. The Artisan development server listens inside the container and publishes a loopback port. BranchQuay supplies `APP_URL` without editing the project's environment file. When the Mix build is missing and L5-Swagger has a literal UI route, the app opens that documentation link. The proxy keeps the original paths and the API base address stays available for copying.

**Docker · Laravel + Mix** is an optional choice for projects with missing Mix assets, a development script and a Yarn Classic or npm lockfile. A separate Node 22 Alpine builder installs locked packages with install scripts disabled. The development script runs offline with read-only source files. Its public output is cached in a labeled Docker volume keyed by project, build layers and script. No generated assets are written into the checkout. Rebuild after source edits by stopping and starting the app. Use a custom Dockerfile or Compose for complex multistage builds, a different frontend toolchain or a production-style web server.

### JavaScript workspaces

Choose an app inside a workspace. Detection skips recognized workspace-wide tasks such as `turbo run dev` and `nx run-many`. Direct Next.js development commands use an assigned loopback port, including scripts with a fixed port. BranchQuay checks for broken package links. Install dependencies and build required workspace libraries before launch. Private package credentials stay with your package manager.

Numeric Node pins in `devEngines.runtime`, `volta.node`, `.node-version` and `.nvmrc` are checked from the app up to the workspace or checkout root. BranchQuay uses a matching local mise or nvm installation, or a matching Node on PATH. It does not download Node or change your shell configuration.

### Startup and diagnostics

The request proxy and both user interfaces share one launch operation per cold start. Background workers do not need a web port. External services are registered by address and Supabase reports its status through its CLI. Managed web processes and containers must open their assigned port. Compose waits for its services and checks the published address. Bind the web port to `127.0.0.1` and connect that service to a network with host access. Databases may stay on internal networks. Inspect the project panel and **Logs** if startup fails. A reachable port does not guarantee that every application route succeeds.

### Swagger UI

Open Swagger UI through the site's BranchQuay URL. Check **Servers**, then choose **Try it out** and **Execute**. The API request appears in **Traffic** with its actual status, even when body capture is off. Reload any documentation tab that was open before starting BranchQuay.

For OpenAPI 3 JSON, the proxy replaces each server list with a local URL using the site's scheme, domain and port. It keeps the first server's path prefix and path variables, including overrides on path items and operations. For Swagger 2 JSON, it sets the local host and schemes and keeps `basePath`. These changes apply to the response served by the proxy. The source files, upstream document, authentication settings and API handlers stay unchanged.

The proxy recognizes common definition routes such as `/openapi.json`, `/swagger/v1/swagger.json`, `/v3/api-docs` and `/docs?api-docs.json`, plus Swagger UI's definition request headers on custom routes. It requests uncompressed JSON and processes at most two documents at a time, up to 4 MiB each. Inline specs, YAML, partial or still-compressed responses, `no-transform` responses and oversized documents pass through unchanged. Check the displayed request URL before executing a request that changes data.

## Project file

Add an optional `branchquay.toml` at the project root. Explicit services replace automatic discovery below that directory. Paths must resolve inside it. Commands are argument arrays or shell-quoted strings, with no implicit shell. Keep credentials out of commands and metadata. The UI and CLI display arguments.

```toml
[services.site]
path = "web"
command = ["npm", "run", "dev", "--", "--port", "{port}"]
framework = "vite"
depends_on = ["database"]
domain = "studio.localhost"

[services.database]
runtime = "supabase"

[idle]
minutes = 20
```

### Manual workers

Attach a background command to a site using its service key. Add the following to the previous example if the project provides the worker script.

```toml
[services.jobs]
path = "web"
worker_of = "site"
command = ["npm", "run", "worker"]
```

The **Worker** section in the site's panel has separate start, stop and log controls. Review worker commands and any queue or database destinations before granting trust. A worker uses the process runtime, has no public route and starts only on an explicit request. Opening the parent site does not start its workers. Workers ignore the site idle timeout and stop when you stop them or quit their manager.

### Site runtimes

The default runtime for a service declared in this file is `process`. The manager sets PORT and substitutes {port} in arguments. A port of zero selects a free port. Set idle minutes to zero to disable idle shutdown. An address conflict adds service IDs to the affected domains.

| Runtime | Local behavior |
| --- | --- |
| process | Starts a process group and captures its output. The command must serve HTTP on the assigned port. |
| docker-php | Builds the PHP environment and runs Laravel with Artisan on container port 8000. |
| docker-php-mix | Also prepares a separate Laravel Mix asset volume. |
| docker | Builds the local Dockerfile. Set port to the container HTTP port if EXPOSE is absent. Stopping removes the container. Persist data separately. |
| compose | Uses a dedicated Compose project. One published TCP port can be dynamically assigned. Set port to the published HTTP port if several ports are published. Stop preserves volumes and stopped resources. The project name includes the server PID, so use explicit external volumes for persistence across server restarts. |
| supabase | Checks CLI status, starts a missing local stack and attaches to an existing one. Only stacks started here are stopped. Configure distinct project IDs and ports yourself for isolated worktrees. |
| external | Records an external dependency. With a port it forwards to an existing loopback service. With project_ref it links to the Supabase Cloud dashboard. No remote credentials, provisioning, migrations or health checks. |

Discovery uses project markers and scripts for Next.js, Vite, Nuxt, SvelteKit, Astro, Angular, NestJS, Express, Fastify, other Node apps, Laravel, Symfony, Django, FastAPI, Flask, Rails, Go, Rust, Maven/Gradle, .NET, static HTML, Docker and Supabase. These are launch suggestions. Override nonstandard entry points, frameworks with host restrictions, workers or port settings in the project file.

## Traffic

The local engine keeps 80 HTTP requests and TCP connections in memory by default. Under **Settings → Flow & requests**, increasing the initial row count above 80 also increases the history limit, up to 300. The status bar shows counts from this rolling history. **Pause** holds the displayed list and its request details while the proxy continues collecting new traffic. The desktop retains references to at most one paused list, even when its requests have left the live history. Resume to show new rows or clear history to discard both lists.

On desktop, blue arrows indicate HTTP and green arrows indicate direct TCP connections. A red route includes a failed request. Orange indicates a mean completed HTTP duration of at least 500 ms. Dashed lines show configured dependencies without matching traffic. Hover over a route to read its statistics. The browser dashboard uses blue dashes for direct TCP. Zoom with the wheel or the graph controls and pan by dragging the background or minimap.

Moving dots show new traffic. Each dot reflects the individual request or connection it represents, so a successful HTTP request can move in blue along a red route with earlier failures. Bursts on a route share dots. Use the request list for exact counts and timings. The desktop displays up to 3 dots per route and 24 in total. Motion stops when the graph is hidden, display is paused or no new requests arrive. The app respects Reduce Motion on macOS and the motion preference in Settings.

Combine search terms such as `method:post status:5xx path:/orders`, `from:web to:api duration:>500ms` or `type:db port:5432`. Regular text also matches methods, paths, endpoints, protocols, ports and status codes. The export button saves matching summaries as local JSON. Paths can contain private data. Exports omit headers, query strings, bodies and span data.

The inspector keeps the last received details of a selected request if it leaves the history. Pin one completed HTTP request, select another and open **Compare** to inspect differences in status, timing, headers and captured JSON. The pinned record lasts until you replace it, unpin it, clear the history or quit. The **Related** tab lists nearby requests with the same destination, method and path. These matches do not establish causality.

The HTTP source is inferred from a matching local Origin or Referer, or an optional X-BranchQuay-Source header containing a project ID. This header is removed before forwarding. These hints are not proof of caller identity. Other requests are labeled Browser or Client.

Request details include the local URL, HTTP version, time to upstream response headers, body transfer time, payload byte counts, query fields, headers and cookie names. Body capture is off at startup. Enable it before making a request to inspect complete, uncompressed JSON and URL-encoded form payloads up to 16 KiB per direction. Filtering masks common credential fields and cookie values. Arbitrary secrets in paths, values or custom headers can still be visible. Use synthetic data. Disabling capture affects new requests. Clear history to discard retained details and counters. The cURL shortcut includes only the method and path, without query, headers or body.

### Optional OpenTelemetry timing

Enable **Receive OTLP JSON for this session** under **Settings → Flow & requests**. Send uncompressed [OTLP/HTTP JSON](https://opentelemetry.io/docs/specs/otlp/) trace batches to `http://127.0.0.1:47831/v1/traces` using `Content-Type: application/json` and `X-BranchQuay: 1`. Use the dashboard port if you changed it. Each batch is limited to 64 KiB. Binary protobuf and gRPC are unsupported.

Open **Timing** for a proxied HTTP request carrying a [W3C traceparent](https://www.w3.org/TR/trace-context/) version 00 header. The waterfall shares a time axis across spans with the same trace ID. The ID is supplied by the caller. Configure propagation in your app to correlate downstream work. BranchQuay leaves the original header intact.

The collector retains up to 64 traces with 64 spans each for the current session. It keeps timing, identifiers, service and database labels, known operation types and error status. It discards raw span names and SQL statements. Treat service names as visible metadata. Disabling collection or clearing history discards collected spans.

### Direct TCP connections

The database and other connection filters show TCP connections observed outside the HTTP proxy. Select an entry to see its endpoints, ports, observation time and socket state. A connection can carry many queries. The database label is inferred from the destination port. The observer reads no SQL or packets. A TIME_WAIT record indicates a recently closed socket.

Tracking requires Linux containers and a trusted local `busybox:latest` image. To provision it explicitly, run `docker pull busybox:latest` on the same Docker daemon. BranchQuay never pulls it automatically. If it is unavailable the dashboard reports the tracking state and proxy requests still work.

- BranchQuay looks up containers for running local service instances, Dockerfile projects and Compose stacks. Local Supabase discovery uses the CLI project label when a matching project ID is available in supabase/config.toml. Host networking and shared network namespaces without a distinct address are skipped.
- Up to 24 helpers run with a read-only filesystem, an unprivileged UID, all capabilities dropped and no host mounts. Each joins only a managed container's network namespace. They read the Linux IPv4 and IPv6 TCP socket tables about once per second. Tracking continues when the window is hidden, while rendering and log polling pause. Stopping the managed stack or quitting the app releases its helpers.
- Container-to-container direction uses the destination listener. For destinations outside the managed set, only common database ports are reported (PostgreSQL 5432, MySQL 3306, MongoDB 27017, Redis 6379 and SQL Server 1433). Host processes, Unix sockets and UDP are outside the scope. Very short connections with no remaining socket state can be missed. Address ambiguity, nonstandard ports, network address translation and port reuse can affect attribution.
- The observer deduplicates up to 4,096 socket tuples and bounds each namespace sample at 512 KiB. A failed or oversized sample can temporarily interrupt tracking. Clearing history does not generate new events for sockets that remain open.

## CLI and MCP

Run `branchquay --help` for commands. Use `branchquay state` to find service IDs.

For an MCP client that uses `mcpServers`, open **Settings → MCP** in the installed app and copy the generated JSON. Merge the BranchQuay entry into the client’s configuration. The command uses the actual app executable and server port. If you move the app, copy the configuration again. Alternatively, use the separate CLI executable with the argument `mcp`. Keep the desktop app or the CLI server running.

The stdio tools expose `state`, `start` and `stop` on the local server. Connected clients can read local project paths and traffic summaries. They can start trusted projects and stop projects. Grant trust in the desktop app, CLI or dashboard. The app does not edit your MCP clients’ settings.

## Verification

```sh
cargo test --locked
cargo build --locked
python3 tests/smoke.py
python3 tests/services.py
python3 tests/traffic.py
python3 tests/swagger.py
```

### Desktop checks

Run the following commands on macOS from the repository root, with ports 49861 through 49864 free. The desktop tests use temporary profiles. The preview feature enables Rune's local test driver and fixture scenes. The standard app build excludes these fixtures.

```sh
(cd desktop && CARGO_TARGET_DIR=../target cargo test --locked)
scripts/build-app.sh --debug
BRANCHQUAY_PORT=49863 python3 tests/desktop.py
(cd desktop && CARGO_TARGET_DIR=../target cargo build --locked --features preview)
BRANCHQUAY_PREVIEW_PORT=49861 python3 tests/rune_workspace.py
BRANCHQUAY_PREVIEW_PORT=49861 python3 tests/rune_engine.py
BRANCHQUAY_PREVIEW_PORT=49861 python3 tests/rune_live.py
BRANCHQUAY_PREVIEW_PORT=49861 python3 tests/rune_debugging.py
python3 tests/rune_geometry.py
```

After `cargo build --locked`, run `python3 tests/engine.py` to verify engine selection, trust, startup and cancellation with isolated test doubles. Run `python3 tests/docker_projects.py` with a local Docker engine, current Compose and a cached `busybox:latest` image to exercise actual builds, dynamic ports, external stops and restarts.

The signed application check verifies window restoration, startup, trust, capture and shutdown. The workspace check exercises keyboard shortcuts, fonts, a manual worker, logs, environment editing and persistence through relaunch. The live preview drives the rendered controls through Rune's standard input and output driver. It checks one HTTPS exchange, redacted cookies, both body tabs and history clearing. The preview port override is only enabled for isolated preview profiles.

The geometry check uses a virtual 120 Hz clock to check the marker paths, label visibility, idle state and Reduce Motion. It also checks control alignment across the traffic view, inspector, folder settings, import preview and resource charts at three window sizes.

For a local load check, run `BRANCHQUAY_PREVIEW_PORT=49861 python3 tests/rune_load.py` with a preview binary. It measures process CPU time, samples RSS once per second and times local HTTPS requests against a disposable project. Pass the binary path as the first argument to test a release preview. The defaults are 60 seconds, 60 requests per second and 30 initial rows. Set `BRANCHQUAY_LOAD_SECONDS`, `BRANCHQUAY_LOAD_RPS` and `BRANCHQUAY_LOAD_ROWS` to vary the load. Repeat with `BRANCHQUAY_LOAD_MOTION=0` to compare the same setup with motion disabled.

With `redis:7-alpine` and `busybox:latest` cached on the local Docker daemon, run the optional check below. This creates a disposable Redis instance, exercises its controls and logs, then checks a direct connection from a Compose client using the graph, database filter and socket details.

```sh
BRANCHQUAY_PREVIEW_PORT=49861 TEST_REDIS=1 TEST_SERVICE_TRAFFIC=1 python3 tests/rune_live.py
```

### Browser and integration checks

With Chrome installed and playwright-core available to Node, run `node tests/dashboard.cjs`, `node tests/flow.cjs` and `node tests/visibility.cjs` for UI coverage.

Run `node tests/swagger-ui.cjs` with `swagger-ui-dist` available to Node or set `SWAGGER_UI_DIST` to a directory containing `swagger-ui-bundle.js`. Set `CHROME_PATH` to use a specific Chromium executable. This test serves a local Swagger UI, executes a request with a query parameter and checks both the upstream request and the recorded traffic.

The second Python check uses a Supabase CLI test double. Set TEST_COMPOSE=1 to also run a temporary Docker Compose stack with an existing local busybox:latest image.

For direct TCP integration testing, run `python3 tests/direct.py` with Docker Compose and local `postgres:17` and `busybox:latest` images. Set TEST_DIRECT_UI=1 to include the dashboard checks in Chrome. The test uses a temporary internal network, verifies a PostgreSQL query and an HTTP response, checks both connection details, then removes its own stack and volumes.

For the service manager, run `TEST_REDIS=1 TEST_SERVICE_TRAFFIC=1 python3 tests/instances.py` and `node tests/services-ui.cjs` sequentially. Both create temporary instances and remove their own test data. Use a local Docker context with the required images available or allow the service manager to download them. The direct connection test also needs a cached busybox:latest.

## Preview limitations

The dashboard shows proxy requests and configured dependencies. It does not inspect unrelated container traffic. The local API assumes a trusted single-user machine. Log filtering is best effort. Long-running builds can block other actions. The desktop build has no automatic updater, Developer ID signature or notarization.
