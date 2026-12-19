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

1. Click **+** in the sidebar or open **Settings → Folders**. Browse or enter an absolute path, choose the scan depth, then add the folder. Repeat for more folders. Depth 0 checks just that directory and linked Git worktrees. Scans repeat every 15 seconds and skip hidden folders and common build directories.
2. Select a site in the sidebar. Its controls appear beside the request list, below the graph. Select a dependency in the site panel to inspect it separately. Click the play button to review the selected site's commands and dependencies. Review the checkout and trust each dependency first. **Trust only** leaves the site stopped. **Trust and start** runs it. Trust permits execution as your account, including future edits at that path. A change to detected launch settings requires another review.
3. Open the address in the site panel using a browser that resolves subdomains of localhost. BranchQuay generates a local certificate authority in `~/.config/branchquay` and leaves your system trust store unchanged. Test a URL using `curl --cacert ~/.config/branchquay/ca.pem URL`. Keep `ca.key` private. A request can start a trusted site and its dependencies.
4. Click the stop button before moving folders or editing stack definitions. Automatic stop defaults to 20 minutes. Use the toolbar timer to override the default or choose a timeout in the site panel. Click the timer beside a site to keep it running. Click again to return to the default. Active dependents keep their dependencies running.

Set `BRANCHQUAY_HOME` to an absolute directory for a separate profile. Set `BRANCHQUAY_PORT` to change the desktop server port and the next port used for HTTPS. Use a distinct profile and two free ports for each simultaneous desktop session.

## Desktop workspace

Running sites appear first. The remaining checkouts are grouped by name, with linked Git worktrees grouped under their main repository. The folder filters include worktrees outside the original folder. Trust and execution are separate for each checkout. Search by name, branch, framework, path or domain. Select a site or graph node to focus the request list. Select it again to clear the focus. The side panel switches to request details when you click a row. A second click on the row returns to the site.

Drag a divider to resize the sidebar, request list or detail panel. Double-click a divider to reset it. Drag the settings title area to move the dialog and its bottom-right corner to resize it. Appearance settings include system, light, dark and seven additional themes, two font settings, text size, compact rows, motion and language. BranchQuay saves the normal window bounds, panel sizes and preferences in the profile.

The toolbar shows CPU and resident memory for the app and its child processes. The history covers up to an hour of the current session, excluding the Docker VM and other system processes. The app collects these samples only when the workspace or resource panel is active. Logs refresh while their dialog is active.

### Desktop shortcuts

| Keys | Action |
|---|---|
| ⌘K | Show running sites. Start typing to search all sites and services. |
| ↑ / ↓, Return, ⌘Return | In the site picker, move, reveal a site, or open a trusted URL in a browser. |
| ⌘B | Collapse or expand the sidebar. |
| ⌘, / ⌘O | Open settings or choose a folder. |
| ⇧⌘M | View CPU and memory. |
| ⌘+ / ⌘− / ⌘0 | Increase, decrease or reset text size. |
| ⌘1 / ⌘2 / ⌘3 | Focus site search, open services, or return to the workspace. |
| ⌘R | Refresh the current view. |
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

The default runtime is `process`. The manager sets PORT and substitutes {port} in arguments. A port of zero selects a free port. Set idle minutes to zero to disable idle shutdown. An address conflict adds service IDs to the affected domains.

| Runtime | Local behavior |
| --- | --- |
| process | Starts a process group and captures its output. The command must serve HTTP on the assigned port. |
| docker | Builds the local Dockerfile. Set port to the container HTTP port if EXPOSE is absent. Stopping removes the container. Persist data separately. |
| compose | Uses a dedicated Compose project. Set port to the published HTTP port if several ports are published. Stop preserves volumes and stopped resources. The project name includes the server PID, so use explicit external volumes for persistence across server restarts. |
| supabase | Checks CLI status, starts a missing local stack and attaches to an existing one. Only stacks started here are stopped. Configure distinct project IDs and ports yourself for isolated worktrees. |
| external | Records an external dependency. With a port it forwards to an existing loopback service. With project_ref it links to the Supabase Cloud dashboard. No remote credentials, provisioning, migrations or health checks. |

Discovery uses project markers and scripts for Next.js, Vite, Nuxt, SvelteKit, Astro, Angular, NestJS, Express, Fastify, other Node apps, Laravel, Symfony, Django, FastAPI, Flask, Rails, Go, Rust, Maven/Gradle, .NET, static HTML, Docker and Supabase. These are launch suggestions. Override nonstandard entry points, frameworks with host restrictions, workers or port settings in the project file.

## Traffic

The main workspace shows up to 80 HTTP requests and TCP connections in a shared, in-memory history. Choose how many rows to show initially in **Settings → Flow & requests**. Use the search control for text and status filters. Select a node or arrow to filter the request list. On the desktop, blue arrows show HTTP requests and green arrows show direct TCP connections. The labels show request counts or destination ports. A red arrow marks a route whose latest request returned an error. Gray dashes show configured dependencies without matching traffic. The browser dashboard uses blue dashes for direct TCP. Use the wheel or zoom buttons to zoom. Drag the graph background or the minimap viewport to pan. Use **Fit** to show the graph and **1:1** to reset the scale. The expand control gives the request list the entire workspace.

The HTTP source is inferred from a matching local Origin or Referer, or an optional X-BranchQuay-Source header containing a project ID. This header is removed before forwarding. These hints are not proof of caller identity. Other requests are labeled Browser or Client.

Request details include the local URL, HTTP version, time to upstream response headers, body transfer time, payload byte counts, query fields, headers and cookie names. Body capture is off at startup. Enable it before making a request to inspect complete, uncompressed JSON and URL-encoded form payloads up to 16 KiB per direction. Filtering masks common credential fields and cookie values. Arbitrary secrets in paths, values or custom headers can still be visible. Use synthetic data. Disabling capture affects new requests. Clear history to discard retained details and counters. The cURL shortcut includes only the method and path, without query, headers or body.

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
```

### Desktop checks

Run the following commands on macOS from the repository root, with ports 49861 through 49864 free. The desktop tests use temporary profiles. The preview feature enables Rune's local test driver and fixture scenes. The standard app build excludes these fixtures.

```sh
(cd desktop && CARGO_TARGET_DIR=../target cargo test --locked)
scripts/build-app.sh --debug
BRANCHQUAY_PORT=49863 python3 tests/desktop.py
(cd desktop && CARGO_TARGET_DIR=../target cargo build --locked --features preview)
BRANCHQUAY_PREVIEW_PORT=49861 python3 tests/rune_workspace.py
BRANCHQUAY_PREVIEW_PORT=49861 python3 tests/rune_live.py
```

The signed application check verifies window restoration, startup, trust, capture and shutdown. The workspace check exercises keyboard shortcuts, fonts, a manual worker, logs, environment editing and persistence through relaunch. The live preview drives the rendered controls through Rune's standard input and output driver. It checks one HTTPS exchange, redacted cookies, both body tabs and history clearing. The preview port override is only enabled for isolated preview profiles.

With `redis:7-alpine` and `busybox:latest` cached on the local Docker daemon, run the optional check below. This creates a disposable Redis instance, exercises its controls and logs, then checks a direct connection from a Compose client using the graph, database filter and socket details.

```sh
BRANCHQUAY_PREVIEW_PORT=49861 TEST_REDIS=1 TEST_SERVICE_TRAFFIC=1 python3 tests/rune_live.py
```

### Browser and integration checks

With Chrome installed and playwright-core available to Node, run `node tests/dashboard.cjs`, `node tests/flow.cjs` and `node tests/visibility.cjs` for UI coverage.

The second Python check uses a Supabase CLI test double. Set TEST_COMPOSE=1 to also run a temporary Docker Compose stack with an existing local busybox:latest image.

For direct TCP integration testing, run `python3 tests/direct.py` with Docker Compose and local `postgres:17` and `busybox:latest` images. Set TEST_DIRECT_UI=1 to include the dashboard checks in Chrome. The test uses a temporary internal network, verifies a PostgreSQL query and an HTTP response, checks both connection details, then removes its own stack and volumes.

For the service manager, run `TEST_REDIS=1 TEST_SERVICE_TRAFFIC=1 python3 tests/instances.py` and `node tests/services-ui.cjs` sequentially. Both create temporary instances and remove their own test data. Use a local Docker context with the required images available or allow the service manager to download them. The direct connection test also needs a cached busybox:latest.

## Preview limitations

The dashboard shows proxy requests and configured dependencies. It does not inspect unrelated container traffic. The local API assumes a trusted single-user machine. Log filtering is best effort. Long-running builds can block other actions. The desktop build has no automatic updater, Developer ID signature or notarization.
