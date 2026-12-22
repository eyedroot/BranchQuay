"use strict";
const words = {
  en: {
    automatic: "Automatic",
    dockerEngine: "Docker engine",
    volumeHint: "Each engine has its own images and volumes. Stop Docker projects and services before switching.",
    switchEngine: "Switch engines and reset trust for Docker projects?",
    startEngine: "Start engine",
    engineLimits: "Colima resources",
    keepLimits: "Current settings",
    starting: "Starting…",
    stopping: "Stopping…",
    startupError: "Startup error",
    routeTitle: "Receiving worktree",
    routeReset: "Reset",
    routeApply: "Switch",
    routeOriginal: "Original",
    routeReview: "Review required",
    routeMissing: "Receiver unavailable",
    routeTrust: "Review and trust both worktrees first.",
    routeConfirm: "Switch all requests for this domain? If the current site is running, it stops after the replacement is ready. The new target keeps its own .env and service connections.",
    routeVisit: "Show receiving worktree",
    changeRuntime: "Change runtime and reset project trust?",
    image: "Base image",
    buildAssets: "Install locked dependencies and build assets in Docker",
    localProcess: "Local process",
    sidebar: "Toggle sidebar",
    close: "Close",
    choose: "Browse…",
    projects: "Projects",
    activity: "Traffic",
    services: "Services",
    settings: "Folders",
    scan: "Scan folders",
    requests: "Requests",
    allProjects: "All projects",
    search: "Search projects",
    all: "All statuses",
    runningOption: "Running",
    stopped: "Stopped",
    traffic: "Traffic",
    trafficHint: "Requests observed by the local proxy appear here.",
    dependencies: "Dependencies",
    folders: "Project folders",
    folderHint:
      "Choose directories to scan for local projects. Depth controls how many levels are searched.",
    path: "Folder path",
    depth: "Depth",
    add: "Add folder",
    empty: "No projects yet",
    emptyText: "Add a folder to discover your local projects.",
    noMatch: "No matching projects",
    noEvents: "No requests observed yet.",
    noDeps: "No dependencies configured.",
    remove: "Remove",
    start: "Start",
    stop: "Stop",
    trust: "Trust and start",
    revoke: "Revoke trust",
    logs: "Logs",
    command: "Command",
    runtime: "Runtime",
    domain: "Domain",
    branch: "Branch",
    noLogs: "No logs available.",
    confirm:
      "Allow this project to execute the displayed command and its configured dependencies?",
    noRoots: "No folders added yet.",
  },
  ko: {
    automatic: "자동",
    dockerEngine: "Docker 엔진",
    volumeHint: "엔진마다 이미지와 볼륨이 따로 저장됩니다. 전환 전에 Docker 프로젝트와 서비스를 중지하세요.",
    switchEngine: "엔진을 변경하고 Docker 프로젝트의 신뢰를 해제할까요?",
    startEngine: "엔진 시작",
    engineLimits: "Colima 리소스 설정",
    keepLimits: "현재 설정 유지",
    starting: "시작 중…",
    stopping: "종료 중…",
    startupError: "시작 오류",
    routeTitle: "수신 워크트리",
    routeReset: "원래대로",
    routeApply: "전환",
    routeOriginal: "기본",
    routeReview: "검토 필요",
    routeMissing: "수신 대상 없음",
    routeTrust: "먼저 두 워크트리의 실행 설정을 검토하고 신뢰해 주세요.",
    routeConfirm: "이 도메인의 모든 요청을 전환할까요? 새 대상이 준비되면 실행 중인 기존 사이트를 중지합니다. 대상 워크트리의 .env와 서비스 연결 설정을 그대로 사용합니다.",
    routeVisit: "수신 워크트리 보기",
    changeRuntime: "실행 방식을 변경하고 프로젝트 신뢰를 해제할까요?",
    image: "기본 이미지",
    buildAssets: "Docker에서 잠금 파일에 맞춰 의존성 설치 후 빌드",
    localProcess: "로컬 프로세스",
    sidebar: "사이드바 보기 및 가리기",
    close: "닫기",
    choose: "폴더 선택…",
    projects: "프로젝트",
    activity: "트래픽",
    services: "서비스",
    settings: "폴더",
    scan: "폴더 검색",
    requests: "요청",
    allProjects: "모든 프로젝트",
    search: "프로젝트 검색",
    all: "전체 상태",
    runningOption: "실행 중",
    stopped: "중지됨",
    traffic: "트래픽",
    trafficHint: "로컬 프록시에서 관측한 요청이 표시됩니다.",
    dependencies: "의존 서비스",
    folders: "프로젝트 폴더",
    folderHint: "프로젝트를 검색할 폴더와 검색 깊이를 지정합니다.",
    path: "폴더 경로",
    depth: "깊이",
    add: "폴더 추가",
    empty: "등록된 프로젝트가 없습니다",
    emptyText: "폴더를 추가하면 프로젝트를 찾을 수 있습니다.",
    noMatch: "일치하는 프로젝트가 없습니다.",
    noEvents: "관측된 요청이 없습니다.",
    noDeps: "설정된 의존 서비스가 없습니다.",
    remove: "목록에서 제거",
    start: "시작",
    stop: "중지",
    trust: "신뢰하고 시작",
    revoke: "신뢰 취소",
    logs: "로그",
    command: "실행 명령",
    runtime: "실행 방식",
    domain: "도메인",
    branch: "브랜치",
    noLogs: "로그가 없습니다.",
    confirm: "표시된 명령과 설정된 의존 서비스의 실행을 허용하시겠습니까?",
    noRoots: "추가된 폴더가 없습니다.",
  },
  ja: {
    automatic: "自動",
    dockerEngine: "Docker エンジン",
    volumeHint: "イメージとボリュームはエンジンごとに保存されます。切り替える前に Docker プロジェクトとサービスを停止してください。",
    switchEngine: "エンジンを切り替えて Docker プロジェクトの信頼を解除しますか？",
    startEngine: "エンジンを起動",
    engineLimits: "Colima のリソース",
    keepLimits: "現在の設定を維持",
    starting: "起動中…",
    stopping: "停止中…",
    startupError: "起動エラー",
    routeTitle: "受信ワークツリー",
    routeReset: "元に戻す",
    routeApply: "切替",
    routeOriginal: "既定",
    routeReview: "要確認",
    routeMissing: "受信先なし",
    routeTrust: "両方のワークツリーを確認して信頼してください。",
    routeConfirm: "このドメインの全リクエストを転送しますか？転送先の準備ができたら現在のサイトを停止します。転送先の .env と接続設定はそのまま使用します。",
    routeVisit: "受信ワークツリーを表示",
    changeRuntime: "実行方式を変更してプロジェクトの信頼を解除しますか？",
    image: "ベースイメージ",
    buildAssets: "Docker で依存関係をインストールしてビルド",
    localProcess: "ローカルプロセス",
    sidebar: "サイドバーを切り替える",
    close: "閉じる",
    choose: "フォルダを選択…",
    projects: "プロジェクト",
    activity: "トラフィック",
    services: "サービス",
    settings: "フォルダー",
    scan: "フォルダーを検索",
    requests: "リクエスト",
    allProjects: "すべてのプロジェクト",
    search: "プロジェクトを検索",
    all: "すべての状態",
    runningOption: "実行中",
    stopped: "停止",
    traffic: "トラフィック",
    trafficHint: "ローカルプロキシで観測したリクエストを表示します。",
    dependencies: "依存サービス",
    folders: "プロジェクトフォルダー",
    folderHint: "検索するフォルダーと深さを指定します。",
    path: "フォルダーパス",
    depth: "深さ",
    add: "フォルダーを追加",
    empty: "プロジェクトがありません",
    emptyText: "フォルダーを追加してプロジェクトを検索します。",
    noMatch: "一致するプロジェクトがありません。",
    noEvents: "リクエストはまだありません。",
    noDeps: "依存サービスは設定されていません。",
    remove: "削除",
    start: "開始",
    stop: "停止",
    trust: "信頼して開始",
    revoke: "信頼を取り消す",
    logs: "ログ",
    command: "コマンド",
    runtime: "実行方式",
    domain: "ドメイン",
    branch: "ブランチ",
    noLogs: "ログはありません。",
    confirm: "表示されたコマンドと依存サービスの実行を許可しますか？",
    noRoots: "フォルダーがありません。",
  },
};
let lang =
    localStorage.getItem("branchquay-language") ||
    (navigator.language.match(/^(ko|ja)/)?.[1] ?? "en"),
  state = { roots: [], projects: [], events: [] },
  view = "projects",
  selected = null;
const $ = (s) => document.querySelector(s);
const t = (k) => words[lang]?.[k] || words.en[k] || k;
const el = (tag, text, cls) => {
  const n = document.createElement(tag);
  if (text !== undefined) n.textContent = text;
  if (cls) n.className = cls;
  return n;
};
function translate() {
  document.documentElement.lang = lang;
  document
    .querySelectorAll("[data-i]")
    .forEach((n) => (n.textContent = t(n.dataset.i)));
  document
    .querySelectorAll("[data-placeholder]")
    .forEach((n) => (n.placeholder = t(n.dataset.placeholder)));

  document.querySelectorAll("[data-label]").forEach((b) => {
    b.title = t(b.dataset.label);
    b.setAttribute("aria-label", b.title);
  });
  $("#search").ariaLabel = t("search");
  $("#filter").ariaLabel = t("all");
  $("#language").value = lang;
  document
    .querySelectorAll("nav button")
    .forEach((n) => (n.title = t(n.dataset.view)));
}
const symbols = {
  envelope: "M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2M3 6l9 7 9-7",
  flowQueue: "M3 6h18M3 12h12M3 18h8M18 10l4 4-4 4",

  grid: "M3 4h7v7H3zM14 4h7v7h-7zM3 15h7v6H3zM14 15h7v6h-7z",
  pulse: "M2 12h5l3-9 4 18 3-9h5",
  folder: "M2 7V6q0-2 2-2h5l3 3h8q2 0 2 2v9q0 2-2 2H4q-2 0-2-2V7Zm0 3h20",
  globe:
    "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M2 12h20M12 2C6 7 6 17 12 22 18 17 18 7 12 2",
  sidebar:
    "M5 4h14q3 0 3 3v10q0 3-3 3H5q-3 0-3-3V7q0-3 3-3M9 4v16M5 8h1M5 11h1",
  search: "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6",
  scan: "M19 8a8.5 8.5 0 1 0 1 7M19 3v5h-5",
  plus: "M12 4v16M4 12h16",
  close: "M6 6l12 12M6 18 18 6",
  chevron: "m9 5 7 7-7 7",
  web: "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M3 9h18M6 6.5h.25M9 6.5h.25",
  terminal: "m4 6 6 6-6 6M12 18h8",
  stack: "M12 3 2 8l10 5 10-5ZM2 12l10 5 10-5M2 16l10 5 10-5",
  database:
    "M4 6a8 3 0 1 0 16 0 8 3 0 1 0-16 0v12a8 3 0 0 0 16 0V6M4 12a8 3 0 0 0 16 0",
};
function icon(name, node = el("i")) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  const path = document.createElementNS(svg.namespaceURI, "path");
  for (const [key, v] of Object.entries({
    d: symbols[name],
    fill: "none",
    stroke: "currentColor",
    "stroke-width": "1.7",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
  }))
    path.setAttribute(key, v);
  svg.append(path);
  node.ariaHidden = "true";
  node.append(svg);
  return node;
}
document
  .querySelectorAll("[data-symbol]")
  .forEach((n) => icon(n.dataset.symbol, n));
let folder = "",
  timer,
  pending,
  lastSnapshot = "",
  logRequest;
const visible = () => !document.hidden && document.hasFocus();
function resume() {
  clearTimeout(timer);
  if (visible()) {
    if (view === "services") services.resume();
    if (view === "activity") traffic.resume();
    refresh();
  } else {
    if (view === "services") services.pause();
    traffic.pause();
    pending?.abort();
    pending = null;
    logRequest?.abort();
    logRequest = null;
  }
}
for (const event of ["focus", "blur", "pageshow", "pagehide"])
  window.addEventListener(event, resume);
document.addEventListener("visibilitychange", resume);
async function api(path, body, signal) {
  const options =
    body === undefined
      ? {}
      : {
          method: "POST",
          headers: { "Content-Type": "application/json", "X-BranchQuay": "1" },
          body: JSON.stringify(body),
        };
  const r = await fetch(path, { ...options, signal });
  const d = await r.json();
  if (!r.ok) throw Error(d.error || r.statusText);
  return d;
}
function notice(e) {
  const n = $("#notice");
  n.textContent = e.message || String(e);
  n.hidden = false;
}
async function refresh(force = false) {
  clearTimeout(timer);
  if (!visible()) return;
  if (pending && !force) return;
  pending?.abort();
  const request = (pending = new AbortController());
  try {
    const data = await api("/api/state", undefined, request.signal);
    if (!visible() || pending !== request) return;
    const snapshot = JSON.stringify([
      view,
      data.roots,
      ["settings", "services"].includes(view) ? null : data.projects,
      view === "activity"
        ? [data.events, data.capture, data.containers, data.tracking]
        : null,
    ]);
    state = data;
    if (snapshot !== lastSnapshot) {
      if (!state.roots.some((r) => r.path === folder)) folder = "";
      render();
      lastSnapshot = snapshot;
    }
    if (
      selected &&
      !logRequest &&
      state.projects.some((p) => p.id === selected && p.running)
    )
      updateLogs(selected);
  } catch (e) {
    if (!request.signal.aborted) notice(e);
  } finally {
    if (pending === request) {
      pending = null;
      if (visible())
        timer = setTimeout(refresh, view === "activity" ? 1500 : 5000);
    }
  }
}
async function action(name, body) {
  try {
    await api("/api/" + name, body);
    $("#notice").hidden = true;
    await refresh(true);
    return true;
  } catch (e) {
    if (!$("#detail").hidden) window.alert(e.message);
    else notice(e);
    return false;
  }
}
function render() {
  $("#heading").textContent = folder ? folder.split("/").pop() : t(view);
  $("#find").hidden = view !== "projects";
  $("#plus").hidden = view === "settings" || view === "services";
  $("#scan").hidden = view === "services";
  document.querySelectorAll("nav button").forEach((b) => {
    if (!folder && view === b.dataset.view)
      b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
  });
  const shortcuts = $("#shortcuts");
  const rootKey = JSON.stringify([state.roots, folder, lang]);
  if (shortcuts.dataset.key !== rootKey) {
    shortcuts.dataset.key = rootKey;
    shortcuts.replaceChildren();
    $("#locations").hidden = !state.roots.length;
    for (const { path } of state.roots) {
      const b = el("button");
      b.title = path;
      b.append(icon("folder"), el("span", path.split("/").pop()));
      if (path === folder) b.setAttribute("aria-current", "page");
      b.onclick = () => navigate("projects", path);
      shortcuts.append(b);
    }
  }
  $("#total").textContent = state.projects.length;
  if (view === "services") return services.render();
  if (view === "settings") return renderRoots();
  if (view === "activity") return traffic.render();
  $("#running").textContent = state.projects.filter((p) => p.running).length;
  $("#requests").textContent = state.projects.reduce(
    (a, p) => a + (p.requests || 0),
    0,
  );
  const list = $("#project-list");

  const q = $("#search").value.toLowerCase(),
    f = $("#filter").value;
  const filtered = state.projects.filter(
    (p) =>
      (!folder || p.path === folder || p.path.startsWith(folder + "/")) &&
      `${p.name} ${p.path} ${p.framework} ${p.branch}`
        .toLowerCase()
        .includes(q) &&
      (f === "all" || (f === "running") === !!(p.running || p.starting || p.stopping)),
  );
  const current = filtered.find((p) => p.id === selected);
  if (selected && !current) closeDetail();
  if (current && $("#detail").dataset.key !== detailKey(current))
    detail(selected);
  const rows = new Map(Array.from(list.children).map((n) => [n.dataset.id, n]));
  if (!filtered.length) {
    list.replaceChildren();
    const box = el("div", undefined, "empty");
    const mark = el("img");
    mark.src = "/icon.png";
    mark.alt = "";
    mark.width = 86;
    mark.height = 86;
    box.append(
      mark,
      el("strong", state.projects.length ? t("noMatch") : t("empty")),
      el("p", state.projects.length ? "" : t("emptyText")),
    );
    if (!state.projects.length) {
      const add = el("button", t("add"), "primary");
      add.onclick = () => $('nav [data-view="settings"]').click();
      box.append(add);
    }
    list.append(box);
    return;
  }
  for (const [index, p] of filtered.entries()) {
    const key = JSON.stringify([
      p.name,
      p.framework,
      p.path,
      p.running,
      p.starting,
      p.stopping,
      p.startup_error,
      p.branch,
      p.runtime,
      lang,
    ]);
    let row = rows.get(p.id);
    rows.delete(p.id);
    if (!row || row.dataset.key !== key) {
      const previous = row;
      row = el("button", undefined, "project");
      row.dataset.id = p.id;
      row.dataset.key = key;
      const kind =
        {
          docker: "stack",
          compose: "stack",
          supabase: "database",
          external: "database",
        }[p.runtime] ||
        (/django|fastapi|flask|go|rust|rails|spring|dotnet|laravel|express|node/i.test(
          p.framework,
        )
          ? "terminal"
          : "web");
      const mark = el("div", undefined, "project-icon");
      mark.dataset.kind = kind;
      mark.append(icon(kind));
      const info = el("div", undefined, "project-info");
      info.append(
        el("strong", p.name),
        el(
          "div",
          [p.framework, p.branch, p.path].filter(Boolean).join("  ·  "),
          "muted",
        ),
      );
      row.append(
        mark,
        info,
        el(
          "span",
          p.starting ? t("starting") : p.stopping ? t("stopping") : p.startup_error ? t("startupError") : p.running ? t("runningOption") : t("stopped"),
          `badge ${p.starting || p.stopping ? "pending" : p.startup_error ? "failed" : p.running ? "on" : ""}`,
        ),
      );
      row.append(icon("chevron"));
      row.onclick = () => detail(p.id);
      row.title = p.path;
      previous?.replaceWith(row);
    }
    if (list.children[index] !== row)
      list.insertBefore(row, list.children[index] || null);
  }
  rows.forEach((row) => row.remove());
  highlight();
}
function renderRoots() {
  const roots = $("#roots");
  roots.replaceChildren();
  if (!state.roots.length) roots.append(el("p", t("noRoots"), "muted"));
  for (const root of state.roots) {
    const row = el("div", undefined, "row"),
      desc = el("span", `${root.path}  ·  ${t("depth")} ${root.depth}`),
      button = el("button", t("remove"));
    button.onclick = () => action("remove", { path: root.path });
    row.append(desc, button);
    roots.append(row);
  }
}
function highlight() {
  for (const row of document.querySelectorAll(".project")) {
    const pressed = String(row.dataset.id === selected);
    if (row.getAttribute("aria-pressed") !== pressed)
      row.setAttribute("aria-pressed", pressed);
  }
}
function runtimeTitle(runtime) {
  return {
    "docker-php": "Docker · Laravel",
    "docker-php-mix": "Docker · Laravel + Mix",
    process: t("localProcess"),
    docker: "Dockerfile",
    compose: "Docker Compose",
  }[runtime] || runtime;
}
function openProject(id) {
  $("#search").value = "";
  $("#filter").value = "all";
  navigate("projects");
  detail(id);
}
function routeOptions(site) {
  const project = (id) => state.projects.find((p) => p.id === id);
  const owner = project(site.route_source_id) || site;
  const receiver = owner.route_unavailable ? null : project(owner.route_target_id) || owner;
  const candidates = (owner.route_candidates || []).map(project).filter(Boolean);
  return { owner, receiver, candidates };
}
function detailKey({ requests, seconds_left, ...project }) {
  const { owner, candidates } = routeOptions(project);
  return JSON.stringify([project, owner.route_target_id,
    [owner, ...candidates].map(p => [p.id, p.branch, p.trusted, p.running])]);
}
function worktreePicker({ owner, receiver, candidates }) {
  const name = p => p.branch || p.name;
  const box = el("section", undefined, "worktree-route");
  const heading = el("div");
  heading.append(el("strong", t("routeTitle")));
  const current = owner.route_target_id || owner.id;
  const select = el("select");
  select.id = "worktree-route";
  select.setAttribute("aria-label", t("routeTitle"));
  if (!receiver) {
    const missing = el("option", t("routeMissing"));
    missing.value = current;
    missing.disabled = missing.selected = true;
    select.append(missing);
  }
  for (const p of [owner, ...candidates]) {
    const label = [name(p), p === owner && t("routeOriginal"), !p.trusted && t("routeReview")];
    const option = el("option", label.filter(Boolean).join(" · "));
    option.value = p.id;
    option.selected = p.id === current;
    select.append(option);
  }
  const apply = el("button", t("routeApply"), "primary");
  apply.id = "route-apply";
  apply.disabled = true;
  select.onchange = () => { apply.disabled = select.value === current; };
  async function change(id) {
    const target = [owner, ...candidates].find(p => p.id === id);
    if (!target || id === current) return;
    if (!owner.trusted || !target.trusted) {
      window.alert(t("routeTrust"));
      openProject(!owner.trusted ? owner.id : target.id);
      return;
    }
    const before = receiver ? name(receiver) : t("routeMissing");
    if (!window.confirm([t("routeConfirm"), "", owner.domain, before + " → " + name(target)].join("\n"))) return;
    select.disabled = apply.disabled = true;
    await action("worktree-route", { id: owner.id, target: id === owner.id ? null : id, previous: current });
    select.disabled = false;
    apply.disabled = select.value === current;
  }
  apply.onclick = () => change(select.value);
  if (current !== owner.id) {
    const reset = el("button", t("routeReset"), "small");
    reset.id = "route-reset";
    reset.onclick = () => change(owner.id);
    heading.append(reset);
  }
  const controls = el("div");
  controls.append(select, apply);
  box.append(heading, el("p", new URL(owner.url).host), controls);
  return box;
}
function detail(id) {
  selected = id;
  const p = state.projects.find((x) => x.id === id);
  if (!p) return;
  highlight();
  $("#detail").hidden = false;
  $("#detail").dataset.key = detailKey(p);
  $("#detail-name").textContent = p.name;
  const root = $("#detail-content");
  root.replaceChildren();
  const grid = el("div", undefined, "detail-grid");
  for (const [label, value] of [
    [t("path"), p.path],
    [t("runtime"), runtimeTitle(p.runtime)],
    ...(p.node_version ? [["Node.js", p.node_version]] : []),
    ...(p.asset_build ? [[t("buildAssets"), p.asset_build]] : []),
    ...(p.engine_name ? [[t("dockerEngine"), p.engine_name]] : []),
    ...(p.runtime_image ? [[t("image"), p.runtime_image]] : []),
    ...(p.startup_error ? [[t("startupError"), p.startup_error]] : []),
    [t("branch"), p.branch || "—"],
    [t("domain"), p.domain || "—"],
    [t("command"), p.command?.join(" ") || "—"],
    [t("dependencies"), p.depends_on?.join(", ") || "—"],
  ]) {
    const cell = el("div");
    cell.append(el("span", label), document.createTextNode(value));
    grid.append(cell);
  }
  root.append(grid);
  const route = routeOptions(p);
  if (route.candidates.length || route.owner.route_target_id)
    root.prepend(worktreePicker(route));
  if (p.runtime_options?.length && !p.running && !p.starting && !p.stopping) {
    const label = el("label", t("runtime") + " ");
    const select = el("select");
    select.id = "project-runtime";
    for (const value of ["", ...p.runtime_options]) {
      const name = value ? runtimeTitle(value) : t("automatic");
      const option = el("option", name);
      option.value = value;
      option.selected = value === (p.runtime_override || "");
      select.append(option);
    }
    select.onchange = async () => {
      if (!window.confirm(t("changeRuntime"))) {
        select.value = p.runtime_override || "";
        return;
      }
      if (!(await action("runtime", { id, runtime: select.value || null })))
        select.value = p.runtime_override || "";
    };
    label.append(select);
    root.append(label);
  }
  if (p.url) {
    const link = el("a", p.open_url || p.url);
    link.href = p.open_url || p.url;
    link.target = "_blank";
    link.rel = "noopener noreferrer";
    root.append(link);
  }
  const actions = el("div", undefined, "actions");
  const run = el(
    "button",
    p.route_target_id && p.trusted ? t("routeVisit") :
      p.stopping ? t("stopping") : p.starting ? t("starting") : p.running ? t("stop") : p.trusted ? t("start") : t("trust"),
    "primary",
  );
  run.disabled = !!(p.starting || p.stopping || (p.trusted && p.route_unavailable));
  run.onclick = async () => {
    if (p.trusted && p.route_target_id) return openProject(p.route_target_id);
    if (!p.running && !p.trusted) {
      const review = [
        t("confirm"), "",
        t("path") + " · " + p.path,
        t("command") + " · " + ((p.command || []).join(" ") || "—"),
        t("runtime") + " · " + runtimeTitle(p.runtime),
        ...(p.engine_name ? [t("dockerEngine") + " · " + p.engine_name] : []),
        ...(p.runtime_image ? [t("image") + " · " + p.runtime_image] : []),
        ...(p.node_version ? ["Node.js · " + p.node_version] : []),
        ...(p.asset_build ? [t("buildAssets") + " · " + p.asset_build] : []),
        t("dependencies") + " · " + ((p.depends_on || []).join(", ") || "—"),
      ];
      if (!window.confirm(review.join("\n"))) return;
      if (!(await action("trust", { id })) || p.route_target_id) return;
    }
    await action(p.running ? "stop" : "start", { id });
  };
  actions.append(run);
  if (p.trusted) {
    const revoke = el("button", t("revoke"), "small");
    revoke.onclick = async () => {
      await action("revoke", { id });
    };
    actions.append(revoke);
  }
  root.append(actions, el("h2", t("logs")));
  const log = el("pre", "…");
  root.append(log);
  updateLogs(id);
}
async function updateLogs(id) {
  const log = $("#detail pre");
  if (!log || !visible()) return;
  logRequest?.abort();
  const request = (logRequest = new AbortController());
  try {
    const data = await api(
      "/api/logs/" + encodeURIComponent(id),
      undefined,
      request.signal,
    );
    const value = data.logs || t("noLogs");
    if (selected === id && log.textContent !== value) log.textContent = value;
  } catch (e) {
    if (!request.signal.aborted) log.textContent = e.message;
  } finally {
    if (logRequest === request) logRequest = null;
  }
}
function closeDetail() {
  logRequest?.abort();
  selected = null;
  $("#detail").hidden = true;
  $("#detail-content").replaceChildren();
  $("#detail").removeAttribute("data-key");
  highlight();
}
function navigate(next, path = "") {
  closeDetail();
  if (view === "activity") traffic.leave();
  if (view === "services") services.leave();
  view = next;
  lastSnapshot = "";
  folder = path;
  for (const v of ["projects", "services", "activity", "settings"])
    $("#" + v + "-view").hidden = v !== view;
  if (view === "services") services.resume();
  render();
}
document
  .querySelectorAll("nav button")
  .forEach((b) => (b.onclick = () => navigate(b.dataset.view)));
$("#close").onclick = closeDetail;
$("#sidebar").onclick = () => document.body.classList.toggle("collapsed");
$("#plus").onclick = () => {
  navigate("settings");
  $("#choose").click();
};
document.addEventListener("keydown", (e) => {
  if (document.querySelector("dialog[open]")) return;
  if (e.key === "Escape" && view === "activity") traffic.escape();
  if (e.key === "Escape" && selected) closeDetail();
  if (e.metaKey && e.key === "f") {
    e.preventDefault();
    if (view === "activity") {
      $("#lookup").select();
      return;
    }
    if (view !== "projects") navigate("projects");
    $("#search").select();
  }
  if (e.metaKey && e.key === "r") {
    e.preventDefault();
    if (view === "services") services.resume();
    else $("#scan").click();
  }
});
$("#language").onchange = (e) => {
  lang = e.target.value;
  translate();
  if (view === "activity" && inspector.id) inspector.resume();
  if (selected) detail(selected);
  localStorage.setItem("branchquay-language", lang);
  render();
};
$("#search").oninput = render;
$("#filter").onchange = render;
$("#scan").onclick = async () => {
  const button = $("#scan");
  button.disabled = true;
  try {
    await action("scan", {});
  } finally {
    button.disabled = false;
  }
};
$("#choose").onclick = async () => {
  try {
    const { path } = await api("/api/choose", {});
    if (path) $('#add-form input[name="path"]').value = path;
  } catch (e) {
    notice(e);
  }
};
$("#add-form").onsubmit = async (e) => {
  e.preventDefault();
  const f = new FormData(e.target);
  if (
    await action("add", { path: f.get("path"), depth: Number(f.get("depth")) })
  )
    e.target.reset();
};
translate();
render();
resume();
