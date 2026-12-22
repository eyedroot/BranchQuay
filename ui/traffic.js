"use strict";
const traffic = (() => {
  const phrases = {
    en: [
      "Service flow",
      "Observed",
      "Dependency",
      "Fit",
      "Requests",
      "Search path or service",
      "All",
      "Errors",
      "In progress",
      "Capture bodies",
      "Clear",
      "Time",
      "Method",
      "Path",
      "Destination",
      "Status",
      "Duration",
      "Size",
      "No requests match.",
      "Add a project to see its connections.",
      "Capture JSON and form bodies up to 16 KiB in memory? Sensitive fields are masked, but private content may remain.",
      "Clear local request history?",
      "Previous",
      "Next",
      "Browser",
      "Client",
      "Capture on",
      "Zoom in",
      "Zoom out",
    ],
    ko: [
      "서비스 흐름",
      "관측된 요청",
      "의존 관계",
      "맞춤",
      "요청 기록",
      "경로 또는 서비스 검색",
      "전체",
      "오류",
      "진행 중",
      "본문 기록",
      "지우기",
      "시각",
      "메서드",
      "경로",
      "대상",
      "상태",
      "소요 시간",
      "크기",
      "조건에 맞는 요청이 없습니다.",
      "프로젝트를 추가하면 연결 관계가 표시됩니다.",
      "JSON과 폼 본문을 16 KiB까지 메모리에 저장할까요? 민감한 필드는 가리지만 개인정보가 남을 수 있습니다.",
      "이 앱에 기록된 요청을 모두 지울까요?",
      "이전",
      "다음",
      "브라우저",
      "클라이언트",
      "본문 기록 중",
      "확대",
      "축소",
    ],
    ja: [
      "サービスの流れ",
      "観測した通信",
      "依存関係",
      "全体表示",
      "リクエスト",
      "パス・サービスを検索",
      "すべて",
      "エラー",
      "処理中",
      "本文を記録",
      "消去",
      "時刻",
      "メソッド",
      "パス",
      "宛先",
      "状態",
      "所要時間",
      "サイズ",
      "該当するリクエストはありません。",
      "プロジェクトを追加してください。",
      "JSONとフォーム本文を16 KiBまでメモリに保存しますか？一部の個人情報が残る可能性があります。",
      "リクエスト履歴を消去しますか？",
      "前へ",
      "次へ",
      "ブラウザ",
      "クライアント",
      "本文を記録中",
      "拡大",
      "縮小",
    ],
  };
  const extra = {
    en: {
      tcp: "Direct TCP",
      database: "Database",
      http: "HTTP",
      tracker: "Container tracking",
      idle: "Idle",
      active: "Active",
      starting: "Starting",
      unavailable: "Unavailable",
      partial: "Partial",
      observed: "Observed connection",
      tlsFailure: "TLS failed",
      unregistered: "Unregistered site",
    },
    ko: {
      tcp: "직접 TCP",
      database: "데이터베이스",
      http: "HTTP",
      tracker: "컨테이너 추적",
      idle: "대기",
      active: "실행 중",
      starting: "시작 중",
      unavailable: "사용 불가",
      partial: "일부 사용 가능",
      observed: "관측된 연결",
      tlsFailure: "TLS 실패",
      unregistered: "미등록 사이트",
    },
    ja: {
      tcp: "直接 TCP",
      database: "データベース",
      http: "HTTP",
      tracker: "コンテナ追跡",
      idle: "待機",
      active: "実行中",
      starting: "起動中",
      unavailable: "利用不可",
      partial: "一部利用可能",
      observed: "観測された接続",
      tlsFailure: "TLS失敗",
      unregistered: "未登録のサイト",
    },
  };
  const x = (key) => extra[lang]?.[key] || extra.en[key] || key;
  const isTcp = (event) => event.kind === "tcp";
  const isTls = (event) => event.kind === "tls";
  const failed = (event) => isTls(event) || event.status >= 400;
  const isDatabase = (event) =>
    isTcp(event) &&
    /postgres|mysql|maria|redis|mongo|mssql|sql server|oracle|clickhouse|cassandra/i.test(
      event.protocol || "",
    );
  const one = (s) => document.querySelector(s);
  const svg = one("#network"),
    scene = one("#scene"),
    feed = one("#events");
  let scale = 1,
    width = 1,
    height = 1,
    layoutKey = "",
    labels = "",
    page = 0,
    selection = [],
    names = new Map(),
    edges = new Map(),
    nodes = new Map();
  const tr = (index) => phrases[lang][index];
  const name = (id) => names.get(id) || id;
  const node = (tag, attrs = {}, text) => {
    const child = document.createElementNS(svg.namespaceURI, tag);
    for (const [k, v] of Object.entries(attrs)) child.setAttribute(k, v);
    if (text !== undefined) child.textContent = text;
    return child;
  };
  function button(group, fn) {
    group.setAttribute("role", "button");
    group.setAttribute("tabindex", 0);
    group.onclick = fn;
    group.onkeydown = (e) => {
      if (["Enter", " "].includes(e.key)) {
        e.preventDefault();
        fn();
      }
    };
  }
  function translate() {
    if (lang === labels) return;
    labels = lang;
    for (const [n, id] of [
      "flow-title",
      "live-label",
      "plan-label",
      "fit",
      "history",
    ].entries())
      one("#" + id).textContent = tr(n);
    const search = one("#lookup");
    search.placeholder = tr(5);
    search.ariaLabel = tr(5);
    const result = one("#result"),
      previous = result.value;
    result.replaceChildren(
      ...[
        "all",
        "errors",
        "pending",
        "2xx",
        "3xx",
        "4xx",
        "5xx",
        "http",
        "tcp",
        "database",
      ].map((v, i) => new Option(i < 3 ? tr(6 + i) : i >= 7 ? x(v) : v, v)),
    );
    result.value = previous || "all";
    one("#clear").textContent = tr(10);
    one("#columns").replaceChildren(
      ...phrases[lang].slice(11, 18).map((v) => el("span", v)),
    );
    for (const [id, i] of [
      ["prev", 22],
      ["next", 23],
      ["zoom", 27],
      ["minus", 28],
    ])
      one("#" + id).title = tr(i);
  }
  function choose(...ids) {
    selection = selection.join(":") === ids.join(":") ? [] : ids;
    page = 0;
    inspector.close();
    table();
  }
  let resizeFrame;
  function scheduleResize() {
    if (resizeFrame !== undefined || !visible() || view !== "activity") return;
    resizeFrame = requestAnimationFrame(() => {
      resizeFrame = undefined;
      resize();
    });
  }
  function resize() {
    if (!visible() || view !== "activity" || !scene.clientWidth) return;
    const fit = Math.min(
      1.18,
      scene.clientWidth / width,
      scene.clientHeight / height,
    );
    const ratio = scale === 0 ? fit : Math.max(0.6, fit) * scale;
    svg.setAttribute(
      "width",
      Math.ceil(Math.max(scene.clientWidth, width * ratio)),
    );
    svg.setAttribute("height", Math.max(scene.clientHeight, height * ratio));
    const w = Number(svg.getAttribute("width")) / ratio,
      h = Number(svg.getAttribute("height")) / ratio;
    svg.setAttribute(
      "viewBox",
      [(width - w) / 2, (height - h) / 2, w, h].join(" "),
    );
  }
  function setup(points, pairs) {
    svg.replaceChildren();
    edges.clear();
    nodes.clear();
    const incoming = new Map(),
      children = new Map(),
      depth = new Map();
    for (const id of points.keys()) {
      incoming.set(id, 0);
      children.set(id, []);
      depth.set(id, 0);
    }
    for (const { from, to } of pairs.values()) {
      children.get(from).push(to);
      incoming.set(to, incoming.get(to) + 1);
    }
    const queue = [...points.keys()].filter((id) => !incoming.get(id));
    for (const id of queue) {
      for (const next of children.get(id)) {
        depth.set(next, Math.max(depth.get(next), depth.get(id) + 1));
        incoming.set(next, incoming.get(next) - 1);
        if (incoming.get(next) === 0) queue.push(next);
      }
    }
    const lanes = [];
    for (const [id, d] of depth) {
      (lanes[d] ??= []).push(id);
    }
    const positions = new Map();
    width = lanes.length * 260 - 60;
    height = Math.max(1, ...lanes.map((l) => l.length)) * 90 + 32;
    lanes.forEach((lane, i) =>
      lane.forEach((id, j) =>
        positions.set(id, [
          24 + i * 260,
          (height - lane.length * 90) / 2 + j * 90 + 45,
        ]),
      ),
    );
    for (const [key, { from, to }] of pairs) {
      const [x, y] = positions.get(from),
        [end, b] = positions.get(to);
      const a = x + 152;
      const route =
        end > a
          ? `M${a} ${y} C${a + 55} ${y} ${end - 55} ${b} ${end - 6} ${b}`
          : `M${a} ${y} C${a + 60} ${y - 55} ${end + 210} ${b + 55} ${end + 157} ${b}`;
      const g = node("g", { class: "wire" });
      const stroke = node("path", { d: route });
      const arrow = node("path", {
        class: "arrow",
        d:
          end > a
            ? `M${end - 8} ${b - 4}l7 4-7 4z`
            : `M${end + 8 + 152} ${b - 4}l-7 4 7 4z`,
      });
      const label = node("title");
      g.append(
        label,
        stroke,
        arrow,
        node("path", { class: "touch", d: route }),
      );
      button(g, () => choose(from, to));
      svg.append(g);
      edges.set(key, { g, stroke, label });
    }
    for (const [id, p] of points) {
      const [left, y] = positions.get(id),
        g = node("g", {
          class: "service",
          transform: `translate(${left} ${y - 28})`,
        });
      const title = id.startsWith("unrouted:") ? x("unregistered") : name(id);
      g.append(
        node("title", {}, title),
        node("rect", { width: 152, height: 56, rx: 12 }),
        node("circle", { cx: 16, cy: 20, r: 4 }),
        node(
          "text",
          { x: 28, y: 24 },
          title.length > 15 ? title.slice(0, 14) + "…" : title,
        ),
        node("text", { x: 28, y: 41, class: "kind" }),
        node("text", { x: 76, y: 70, "text-anchor": "middle", class: "failed-host" }),
      );
      button(g, () => choose(id));
      svg.append(g);
      nodes.set(id, g);
    }
    resize();
  }
  function diagram() {
    const points = new Map(),
      pairs = new Map();
    names = new Map(state.projects.map((p) => [p.id, p.name]));
    const projectName = (id) =>
      state.projects.find((p) => p.id === id)?.name || id;
    for (const container of state.containers || [])
      names.set(container.id, container.name);
    for (const event of state.events)
      if (isTcp(event)) {
        names.set(
          event.from,
          event.source_name || names.get(event.from) || event.from,
        );
        names.set(
          event.to,
          event.target_name || names.get(event.to) || event.to,
        );
      }
    for (const event of state.events)
      if (!isTcp(event) && event.to?.startsWith("unrouted:") && event.request_host)
        names.set(event.to, event.request_host);
    names.set("Browser", tr(24));
    names.set("Client", tr(25));
    function add(from, to, event) {
      if (!from || !to || from === to) return;
      const key = from + ":" + to;
      if (!pairs.has(key)) pairs.set(key, { from, to, count: 0 });
      const pair = pairs.get(key);
      if (event) {
        pair.last ??= event;
        pair.count++;
      }
    }
    const clients = new Set(
      state.events
        .map((e) => e.from)
        .filter((id) => ["Browser", "Client"].includes(id)),
    );
    for (const id of [...clients].sort()) points.set(id, { running: true });
    const active = new Set(state.events.flatMap((e) => [e.from, e.to]));
    for (const p of state.projects) {
      const deps = p.dependency_ids || [];
      if (p.running || p.starting || p.stopping || p.startup_error || active.has(p.id) || deps.length) points.set(p.id, p);
      for (const id of deps) {
        active.add(id);
        add(p.id, id);
      }
    }
    for (const p of state.projects)
      if (active.has(p.id) || (!pairs.size && !state.events.length))
        points.set(p.id, p);
    for (const container of state.containers || []) {
      if (active.has(container.id))
        points.set(container.id, {
          name: container.name,
          framework: projectName(container.project) || x("tcp"),
          running: true,
        });
    }
    for (const event of state.events.filter(isTcp)) {
      if (!points.has(event.from))
        points.set(event.from, {
          name: event.source_name || event.from,
          framework: projectName(event.source_project) || x("tcp"),
          running: false,
        });
      if (!points.has(event.to))
        points.set(event.to, {
          name: event.target_name || event.to,
          framework:
            projectName(event.target_project) || event.protocol || x("tcp"),
          running: false,
        });
    }
    for (const event of state.events)
      if (!isTcp(event) && event.to?.startsWith("unrouted:") && event.request_host && !points.has(event.to))
        points.set(event.to, { name: event.request_host, framework: x("unavailable"), running: false });
    for (const event of state.events) {
      if (!points.has(event.from) || !points.has(event.to)) continue;
      add(event.from, event.to, event);
    }
    one("#no-flow").hidden = !!points.size;
    one("#no-flow").textContent = tr(19);
    const key = JSON.stringify([
      lang,
      [...points].map(([id, p]) => [id, p.name, p.framework]),
      [...pairs.keys()].sort(),
    ]);
    if (key !== layoutKey) {
      layoutKey = key;
      setup(points, pairs);
    }
    const failedTargets = new Map();
    for (const event of state.events)
      if (failed(event) && event.request_host && !failedTargets.has(event.to))
        failedTargets.set(event.to, event.request_host);
    for (const [id, g] of nodes) {
      const p = points.get(id);
      const phase = p?.starting ? t("starting") : p?.stopping ? t("stopping") :
        p?.startup_error ? t("startupError") : "";
      g.classList.toggle("online", !!p?.running);
      g.classList.toggle("pending", !!(p?.starting || p?.stopping));
      g.classList.toggle("startup-failed", !!p?.startup_error);
      const kind = p?.framework || "HTTP";
      g.querySelector(".kind").textContent = phase || (kind.length > 19 ? kind.slice(0,18) + "…" : kind);
      const host = failedTargets.get(id) || "";
      g.classList.toggle("failed-target", !!host);
      g.querySelector(".failed-host").textContent =
        host.length > 26 ? host.slice(0, 10) + "…" + host.slice(-15) : host;
      g.querySelector("title").textContent =
        host && name(id) !== host ? name(id) + " · " + host : name(id);
    }
    for (const [key, { g, stroke, label }] of edges) {
      const { last, count, from, to } = pairs.get(key);
      g.classList.toggle("observed", !!last);
      g.classList.toggle("failure", !!last && failed(last));
      g.classList.toggle("direct", !!last && isTcp(last));
      label.textContent = `${name(from)} → ${name(to)} · ${last ? (isTcp(last) ? `${x("observed")} · ${last.protocol || "TCP"} :${last.port}` : [count, last.request_host, last.proxy_error].filter(Boolean).join(" · ")) : tr(2)}`;
      if (last?.id && last.id !== g.lastId) {
        g.lastId = last.id;
        if (
          Date.now() - last.at < 5000 &&
          !matchMedia("(prefers-reduced-motion: reduce)").matches
        ) {
          const pulse = stroke.cloneNode();
          pulse.setAttribute("class", "pulse");
          pulse.setAttribute("pathLength", "100");
          g.querySelector(".pulse")?.remove();
          g.append(pulse);
          pulse.onanimationend = () => pulse.remove();
        }
      }
    }
  }
  function table() {
    const q = one("#lookup").value.toLowerCase(),
      f = one("#result").value;
    const rows = state.events.filter((e) => {
      if (selection.length === 1 && ![e.from, e.to].includes(selection[0]))
        return false;
      if (
        selection.length === 2 &&
        (selection[0] !== e.from || selection[1] !== e.to)
      )
        return false;
      if (
        f !== "all" &&
        !(f === "tcp"
          ? isTcp(e)
          : f === "database"
            ? isDatabase(e)
            : f === "http"
              ? !isTcp(e) && !isTls(e)
              : f === "pending"
                ? !isTcp(e) && !isTls(e) && !e.complete
                : f === "errors"
                  ? failed(e)
                  : String(e.status)[0] === f[0])
      )
        return false;
      return [
        e.method,
        e.path,
        e.status,
        e.protocol,
        e.port,
        e.request_host,
        e.proxy_error,
        name(e.to),
        name(e.from),
      ]
        .join(" ")
        .toLowerCase()
        .includes(q);
    });
    const filter = one("#selection");
    one("#selected-route").hidden = !selection.length;
    const p = selection.length === 1 && state.projects.find(p => p.id === selection[0]);
    const open = one("#route-open");
    open.hidden = !(p && (p.route_source_id || p.route_target_id || p.route_candidates?.length));
    open.textContent = t("routeTitle");
    open.onclick = () => openProject(p.id);
    filter.textContent = selection.map(name).join(" → ") + "  ×";
    for (const [id, g] of nodes)
      g.classList.toggle("chosen", selection.includes(id));
    for (const [id, { g }] of edges)
      g.classList.toggle("chosen", selection.join(":") === id);
    page = Math.max(0, Math.min(page, Math.ceil(rows.length / 30) - 1));
    const start = page * 30,
      slice = rows.slice(start, start + 30);
    one("#prev").disabled = !page;
    one("#next").disabled = start + 30 >= rows.length;
    one("#range").textContent = rows.length
      ? `${start + 1}–${start + slice.length} / ${rows.length}`
      : "0";
    if (!rows.length) {
      feed.replaceChildren(
        el("p", state.events.length ? tr(18) : t("noEvents")),
      );
      return;
    }
    feed.querySelector("p")?.remove();
    while (feed.children.length > slice.length) feed.lastElementChild.remove();
    slice.forEach((e, i) => {
      let row = feed.children[i];
      if (!row) {
        row = el("button", undefined, "request-line row");
        for (let j = 0; j < 7; j++) row.append(el("span"));
        row.onclick = () => {
          if (row.entry.id) {
            inspector.open(row.entry.id);
            highlight();
          }
        };
        feed.append(row);
      }
      row.entry = e;
      const bytes = e.response_bytes || 0;
      const values = [
        e.at ? new Date(e.at).toTimeString().slice(0, 8) : "—",
        isTls(e) ? "TLS" : isTcp(e) ? "TCP" : e.method || "HTTP",
        isTls(e) ? "—" : isTcp(e) ? `${e.protocol || "TCP"} :${e.port}` : e.path || "/",
        e.request_host && failed(e) && name(e.to) !== e.request_host ? `${name(e.to)} · ${e.request_host}` : name(e.to),
        isTls(e) ? x("tlsFailure") : isTcp(e) ? x("observed") : e.status || "…",
        isTcp(e) || isTls(e) ? "—" : e.complete ? e.duration_ms + " ms" : "…",
        isTcp(e) || isTls(e)
          ? "—"
          : bytes < 1024
            ? bytes + " B"
            : (bytes / 1024).toFixed(1) + " KB",
      ];
      values.forEach((v, j) => {
        const cell = row.children[j];
        if (cell.textContent !== String(v)) cell.textContent = v;
      });
      row.title = [
        name(e.from) + " → " + name(e.to),
        e.request_host !== name(e.to) && e.request_host,
        e.path,
      ].filter(Boolean).join(" · ");
      row.classList.toggle("failed", failed(e));
      row.classList.toggle("direct", isTcp(e));
    });
    highlight();
  }
  function highlight() {
    for (const row of feed.querySelectorAll(".row"))
      row.classList.toggle(
        "picked",
        !!inspector.id && row.entry.id === inspector.id,
      );
  }
  function render() {
    if (!visible() || view !== "activity") return;
    translate();
    diagram();
    table();
    let tracker = one("#container-tracker");
    if (!tracker) {
      tracker = el("p", "", "container-tracker");
      tracker.id = "container-tracker";
      one("#scene").append(tracker);
    }
    const tracking = state.tracking;
    tracker.hidden =
      !tracking ||
      (tracking.status === "idle" && !(state.containers || []).length);
    tracker.textContent = tracking
      ? `${x("tracker")} · ${x(tracking.status)}${tracking.message ? ` — ${tracking.message}` : ""}`
      : "";
    const capture = one("#capture");
    capture.textContent = tr(state.capture ? 26 : 9);
    capture.setAttribute("aria-pressed", String(!!state.capture));
    if (inspector.id && !state.events.some((e) => e.id === inspector.id))
      inspector.close();
    else if (inspector.id) inspector.sync();
  }
  function pause() {
    if (resizeFrame !== undefined) {
      cancelAnimationFrame(resizeFrame);
      resizeFrame = undefined;
    }
    inspector.pause();
    svg.querySelectorAll(".pulse").forEach((n) => n.remove());
  }
  function resume() {
    inspector.resume();
    resize();
  }
  function escape() {
    if (inspector.id) inspector.close();
    else if (selection.length) choose();
  }
  function leave() {
    pause();
    inspector.close();
  }
  one("#capture").onclick = async () => {
    if (!state.capture && !confirm(tr(20))) return;
    await action("capture", { enabled: !state.capture });
  };
  one("#clear").onclick = async () => {
    if (confirm(tr(21))) {
      inspector.close();
      selection = [];
      await action("clear", {});
    }
  };
  one("#lookup").oninput = one("#result").onchange = () => {
    page = 0;
    table();
  };
  one("#selection").onclick = () => choose();
  for (const [key, n] of [
    ["prev", -1],
    ["next", 1],
  ])
    one("#" + key).onclick = () => {
      page += n;
      table();
      one("#log-table").scrollTop = 0;
    };
  function zoom(factor) {
    scale = Math.max(0.35, Math.min(4, (scale || 1) * factor));
    resize();
  }
  one("#minus").onclick = () => zoom(0.82);
  one("#zoom").onclick = () => zoom(1.22);
  one("#fit").onclick = () => {
    scale = 0;
    resize();
  };
  scene.onwheel = (e) => {
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      zoom(e.deltaY > 0 ? 0.91 : 1.1);
    }
  };
  scene.onpointerdown = (e) => {
    if (e.target !== svg) return;
    scene.setPointerCapture(e.pointerId);
    const x = e.clientX + scene.scrollLeft,
      y = e.clientY + scene.scrollTop;
    scene.onpointermove = (m) => {
      scene.scrollLeft = x - m.clientX;
      scene.scrollTop = y - m.clientY;
    };
  };
  scene.onlostpointercapture = () => (scene.onpointermove = null);
  const splitter = one("#splitter");
  splitter.onpointerdown = (e) => {
    splitter.setPointerCapture(e.pointerId);
    const start = scene.getBoundingClientRect().top;
    splitter.onpointermove = (m) =>
      (scene.style.flexBasis =
        Math.min(
          one("#monitor").clientHeight - 220,
          Math.max(110, m.clientY - start),
        ) + "px");
  };
  splitter.onlostpointercapture = () => (splitter.onpointermove = null);
  document.addEventListener(
    "DOMContentLoaded",
    () => new ResizeObserver(scheduleResize).observe(scene),
    { once: true },
  );
  new MutationObserver(highlight).observe(one("#inspector"), {
    attributes: true,
    attributeFilter: ["hidden"],
  });
  return { render, pause, resume, leave, escape };
})();
