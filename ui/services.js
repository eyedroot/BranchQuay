"use strict";
const services = (() => {
  const words = {
    en: {
      instances: "Service instances",
      cache: "Cache",
      queue: "Queue",
      mail: "Mail",
      archive: "Archive",
      portHint: "Set the port to 0 to assign a free local port.",
      image: "Docker image",
      network: "Docker network",
      internal: "Container address",
      lifetime:
        "Containers keep running when you quit BranchQuay. Stop them here when finished.",
      connectionTitle: "Connection information",

      title: "Services",
      subtitle: "Run local databases and development tools.",
      add: "Add service",
      refresh: "Refresh",
      loading: "Loading services…",
      empty: "No services yet",
      hint: "Choose a service to create a local instance.",
      docker: "Docker is unavailable. Start Docker to manage services.",
      catalog: "Choose a service",
      search: "Search services",
      cancel: "Cancel",
      next: "Configure",
      create: "Create and start",
      name: "Name",
      version: "Version",
      port: "Port",
      webPort: "Web UI port",
      auto: "0 for automatic",
      connection: "Connection",
      address: "Host",
      status: "Status",
      volume: "Data volume",
      none: "None",
      start: "Start",
      stop: "Stop",
      remove: "Remove",
      removeConfirm:
        "Remove this service? Its data volume and credentials will be kept in Archived.",
      removeTemporary: "Remove this service?",
      archived: "Archived",
      restore: "Restore",
      web: "Open web UI",
      credentials: "Show credentials",
      hide: "Hide credentials",
      username: "Username",
      password: "Password",
      database: "Database",
      copy: "Copy",
      copied: "Copied",
      error: "Unable to load services.",
      failed: "Action failed.",
      back: "Back",
      noResults: "No matching services.",
      persistent: "Persistent data",
      ephemeral: "Temporary data",
      running: "Running",
      stopped: "Stopped",
      missing: "Missing",
      unknown: "Unknown",
      starting: "Starting",
      errorStatus: "Error",
      optional: "optional",
      details: "Details",
      startingAction: "Working…",
      host: "127.0.0.1",
    },
    ko: {
      instances: "서비스 인스턴스",
      cache: "캐시",
      queue: "메시지 큐",
      mail: "메일",
      archive: "보관",
      portHint: "포트를 0으로 두면 사용 가능한 로컬 포트를 배정합니다.",
      image: "Docker 이미지",
      network: "Docker 네트워크",
      internal: "컨테이너 접속 주소",
      lifetime:
        "앱을 종료해도 인스턴스는 계속 실행됩니다. 사용을 마치면 여기서 중지하세요.",
      connectionTitle: "접속 정보",

      title: "서비스",
      subtitle: "로컬 데이터베이스와 개발 도구를 실행합니다.",
      add: "서비스 추가",
      refresh: "새로고침",
      loading: "서비스를 불러오는 중…",
      empty: "서비스가 없습니다",
      hint: "서비스를 선택해 로컬 인스턴스를 만들어 보세요.",
      docker: "Docker에 연결할 수 없습니다. Docker를 실행해 주세요.",
      catalog: "서비스 선택",
      search: "서비스 검색",
      cancel: "취소",
      next: "설정",
      create: "생성하고 시작",
      name: "이름",
      version: "버전",
      port: "포트",
      webPort: "웹 UI 포트",
      auto: "자동 할당은 0",
      connection: "연결 정보",
      address: "호스트",
      status: "상태",
      volume: "데이터 볼륨",
      none: "없음",
      start: "시작",
      stop: "중지",
      remove: "삭제",
      removeConfirm:
        "서비스를 삭제할까요? 데이터 볼륨과 인증 정보는 보관됩니다.",
      removeTemporary: "서비스를 삭제할까요?",
      archived: "보관됨",
      restore: "복원",
      web: "웹 UI 열기",
      credentials: "인증 정보 표시",
      hide: "인증 정보 숨기기",
      username: "사용자 이름",
      password: "비밀번호",
      database: "데이터베이스",
      copy: "복사",
      copied: "복사됨",
      error: "서비스를 불러오지 못했습니다.",
      failed: "작업을 완료하지 못했습니다.",
      back: "뒤로",
      noResults: "일치하는 서비스가 없습니다.",
      persistent: "데이터 유지",
      ephemeral: "임시 데이터",
      running: "실행 중",
      stopped: "중지됨",
      missing: "없음",
      unknown: "알 수 없음",
      starting: "시작 중",
      errorStatus: "오류",
      optional: "선택",
      details: "상세",
      startingAction: "처리 중…",
      host: "127.0.0.1",
    },
    ja: {
      instances: "インスタンス",
      cache: "キャッシュ",
      queue: "キュー",
      mail: "メール",
      archive: "アーカイブ",
      portHint: "ポートに 0 を指定すると空きポートを割り当てます。",
      image: "Docker イメージ",
      network: "Docker ネットワーク",
      internal: "コンテナ接続先",
      lifetime:
        "アプリ終了後もインスタンスは動作します。使用後はここで停止してください。",
      connectionTitle: "接続情報",

      title: "サービス",
      subtitle: "ローカルのデータベースと開発ツールを実行します。",
      add: "サービスを追加",
      refresh: "更新",
      loading: "サービスを読み込み中…",
      empty: "サービスがありません",
      hint: "サービスを選択してローカルインスタンスを作成します。",
      docker: "Dockerに接続できません。Dockerを起動してください。",
      catalog: "サービスを選択",
      search: "サービスを検索",
      cancel: "キャンセル",
      next: "設定",
      create: "作成して開始",
      name: "名前",
      version: "バージョン",
      port: "ポート",
      webPort: "Web UI ポート",
      auto: "自動割り当ては 0",
      connection: "接続情報",
      address: "ホスト",
      status: "状態",
      volume: "データボリューム",
      none: "なし",
      start: "開始",
      stop: "停止",
      remove: "削除",
      removeConfirm:
        "サービスを削除しますか？データボリュームと認証情報は保管されます。",
      removeTemporary: "サービスを削除しますか？",
      archived: "保管済み",
      restore: "復元",
      web: "Web UIを開く",
      credentials: "認証情報を表示",
      hide: "認証情報を隠す",
      username: "ユーザー名",
      password: "パスワード",
      database: "データベース",
      copy: "コピー",
      copied: "コピー済み",
      error: "サービスを読み込めませんでした。",
      failed: "操作に失敗しました。",
      back: "戻る",
      noResults: "一致するサービスがありません。",
      persistent: "データを保持",
      ephemeral: "一時データ",
      running: "実行中",
      stopped: "停止",
      missing: "見つかりません",
      unknown: "不明",
      starting: "起動中",
      errorStatus: "エラー",
      optional: "任意",
      details: "詳細",
      startingAction: "処理中…",
      host: "127.0.0.1",
    },
  };
  const tr = (key) => words[lang]?.[key] || words.en[key] || key;
  let data = null,
    error = "",
    pending = null,
    serial = 0,
    timer = null,
    ticks = 0,
    paused = true,
    busy = false,
    modal = null;
  const root = () => document.querySelector("#services-view");
  const button = (label, fn, cls = "") => {
    const b = el("button", label, cls);
    b.type = "button";
    b.onclick = fn;
    return b;
  };
  function cancelFetch() {
    serial++;
    pending?.abort();
    pending = null;
    clearTimeout(timer);
    timer = null;
  }
  function active() {
    return !paused && visible() && view === "services";
  }
  function closeModal() {
    if (!modal) return;
    modal.close();
    modal.remove();
    modal = null;
  }
  function dialog(title) {
    closeModal();
    const d = el("dialog", undefined, "service-dialog");
    const head = el("div", undefined, "service-dialog-head");
    head.append(el("h2", title), button("×", closeModal, "service-close"));
    d.append(head);
    d.addEventListener("close", () => {
      if (modal === d) {
        modal = null;
        d.remove();
      }
    });
    document.body.append(d);
    modal = d;
    d.showModal();
    return d;
  }
  function description(textValue) {
    return el("p", textValue, "service-muted");
  }
  function badge(kind) {
    const category = data.catalog.find((c) => c.kind === kind)?.category;
    const mark = el("div", undefined, "service-mark");
    mark.dataset.service = kind;
    mark.append(
      icon(
        { cache: "stack", queue: "flowQueue", mail: "envelope" }[category] ||
          "database",
      ),
    );
    return mark;
  }
  function status(value) {
    return tr(value === "error" ? "errorStatus" : value);
  }
  function row(label, value) {
    const node = el("div", undefined, "service-detail-row");
    node.append(
      el("span", label),
      el("strong", value == null || value === "" ? "—" : String(value)),
    );
    return node;
  }
  async function refresh(reset = false) {
    if (!active()) return;
    if (reset) ticks = 0;
    cancelFetch();
    const sequence = serial;
    pending = new AbortController();
    try {
      const result = await api("/api/services", undefined, pending.signal);
      if (sequence !== serial || !active()) return;
      data = result;
      error = "";
      render();
      if (
        (data.instances || []).some((i) => i.status === "starting") &&
        ticks < 10
      ) {
        ticks++;
        timer = setTimeout(() => refresh(), 2000);
      }
    } catch (e) {
      if (sequence !== serial || e.name === "AbortError") return;
      error = e.message || tr("error");
      render();
    } finally {
      if (sequence === serial) pending = null;
    }
  }
  async function act(action, body) {
    if (busy) return false;
    busy = true;
    try {
      await api("/api/services/" + action, body);
      error = "";
      return true;
    } catch (e) {
      error = e.message || tr("failed");
      if (modal?.open) {
        modal.querySelector(".service-error")?.remove();
        modal.append(el("p", error, "service-error"));
      }
      return false;
    } finally {
      busy = false;
      render();
      if (active()) refresh(true);
    }
  }
  function openDetails(instance) {
    const d = dialog(instance.name);
    const info = el("div", undefined, "service-detail");
    info.append(
      row(tr("status"), status(instance.status)),
      row(tr("address"), tr("host")),
      row(tr("port"), instance.port),
      row(tr("version"), instance.version),
      row(tr("network"), instance.network),
      row(tr("internal"), instance.name + ":" + instance.internal_port),
      row(tr("database"), instance.database),
      row(tr("volume"), instance.volume || tr("none")),
    );
    if (instance.error) info.append(el("p", instance.error, "service-error"));
    d.append(info);
    if (instance.web_port && instance.status === "running") {
      const a = el("a", tr("web"), "service-link");
      a.href = "http://127.0.0.1:" + instance.web_port;
      a.target = "_blank";
      a.rel = "noopener noreferrer";
      d.append(a);
    }
    const creds = el("div", undefined, "service-credentials");
    const reveal = button(tr("credentials"), async () => {
      reveal.disabled = true;
      try {
        const result = await api("/api/services/credentials", {
          id: instance.id,
        });
        if (!d.open || !active()) return;
        creds.replaceChildren();
        for (const key of ["username", "password", "database"])
          if (result[key]) {
            const line = el("div", undefined, "service-secret");
            line.append(row(tr(key), result[key]));
            const copy = button(tr("copy"), async () => {
              try {
                await navigator.clipboard.writeText(result[key]);
                copy.textContent = tr("copied");
              } catch (e) {
                creds.append(el("p", e.message, "service-error"));
              }
            });
            line.append(copy);
            creds.append(line);
          }
        const hide = button(tr("hide"), () => {
          creds.replaceChildren();
          reveal.hidden = false;
        });
        creds.append(hide);
        reveal.hidden = true;
      } catch (e) {
        creds.replaceChildren(el("p", e.message, "service-error"));
      } finally {
        reveal.disabled = false;
      }
    });
    reveal.classList.add("service-reveal");
    if (instance.auth) d.append(reveal, creds);
    const actions = el("div", undefined, "service-actions");
    const toggle = button(
      tr(instance.status === "running" ? "stop" : "start"),
      async () => {
        toggle.disabled = true;
        if (
          await act(instance.status === "running" ? "stop" : "start", {
            id: instance.id,
          })
        )
          closeModal();
        else toggle.disabled = false;
      },
      "primary",
    );
    toggle.disabled = busy || !data?.docker || instance.status === "starting";
    const remove = button(
      tr(instance.volume ? "archive" : "remove"),
      async () => {
        if (!confirm(tr(instance.volume ? "removeConfirm" : "removeTemporary")))
          return;
        remove.disabled = true;
        if (await act("remove", { id: instance.id })) closeModal();
        else remove.disabled = false;
      },
      "service-destructive",
    );
    remove.disabled = busy || !data?.docker || instance.status === "starting";
    actions.append(toggle, remove);
    d.append(actions);
  }
  function configure(entry) {
    const d = dialog(entry.title);
    const form = el("form", undefined, "service-form");
    const fields = {};
    function field(key, kind, options) {
      const label = el("label");
      label.append(el("span", tr(key)));
      const input = kind === "select" ? el("select") : el("input");
      if (kind === "select")
        for (const value of options) {
          const option = el("option", value);
          option.value = value;
          input.append(option);
        }
      else input.type = kind;
      fields[key] = input;
      label.append(input);
      form.append(label);
      return input;
    }
    const name = field("name", "text");
    let proposed = entry.kind;
    const used = new Set(
      [...data.instances, ...(data.archived || [])].map((i) =>
        i.name.toLowerCase(),
      ),
    );
    for (let index = 2; used.has(proposed); index++)
      proposed = entry.kind + "-" + index;
    name.value = proposed;
    name.required = true;
    name.maxLength = 48;
    name.pattern = "[A-Za-z0-9][A-Za-z0-9_\\-]{0,47}";
    field("version", "select", entry.versions || []);
    const port = field("port", "number");
    port.min = "0";
    port.max = "65535";
    port.value = "0";
    port.placeholder = tr("auto");
    if (entry.web_port !== null && entry.web_port !== undefined) {
      const web = field("webPort", "number");
      web.min = "0";
      web.max = "65535";
      web.value = "0";
      web.placeholder = tr("auto");
    }
    form.append(description(tr("portHint")));
    const image = description("");
    const showVersion = () => {
      image.textContent =
        tr("image") +
        "   " +
        entry.image +
        ":" +
        fields.version.value +
        " · " +
        tr(entry.persistent ? "persistent" : "ephemeral");
    };
    fields.version.onchange = showVersion;
    showVersion();
    form.append(image);
    const controls = el("div", undefined, "service-actions");
    controls.append(button(tr("back"), picker));
    const submit = el("button", tr("create"), "primary");
    submit.type = "submit";
    controls.append(submit);
    form.append(controls);
    form.onsubmit = async (e) => {
      e.preventDefault();
      submit.disabled = true;
      submit.textContent = tr("startingAction");
      const ok = await act("create", {
        name: name.value.trim(),
        kind: entry.kind,
        version: fields.version.value,
        port: Number(port.value),
        web_port: Number(fields.webPort?.value || 0),
      });
      if (ok) closeModal();
      else {
        submit.disabled = false;
        submit.textContent = tr("create");
      }
    };
    d.append(form);
    name.focus();
  }
  function picker() {
    const d = dialog(tr("catalog"));
    const input = el("input");
    input.type = "search";
    input.placeholder = tr("search");
    input.className = "service-search";
    input.setAttribute("aria-label", tr("search"));
    const list = el("div", undefined, "service-catalog");
    function update() {
      list.replaceChildren();
      const q = input.value.toLowerCase();
      const matches = (data?.catalog || []).filter((c) =>
        `${c.title} ${c.kind} ${tr(c.category)}`.toLowerCase().includes(q),
      );
      for (const entry of matches) {
        const card = button("", () => configure(entry), "service-catalog-item");
        const detail = el("div");
        detail.append(
          el("strong", entry.title),
          el("small", tr(entry.category) + " · " + entry.port),
        );
        card.append(
          badge(entry.kind),
          detail,
          el("span", "›", "service-chevron"),
        );
        list.append(card);
      }
      if (!matches.length) list.append(description(tr("noResults")));
    }
    input.oninput = update;
    d.append(input, list);
    update();
    input.focus();
  }
  function render() {
    const section = root();
    if (!section) return;
    section.replaceChildren();
    const header = el("div", undefined, "services-header"),
      title = el("div");
    title.append(el("h2", tr("instances")), description(tr("subtitle")));
    const controls = el("div", undefined, "service-actions");
    controls.append(
      button(tr("refresh"), () => refresh(true)),
      button(tr("add"), picker, "primary"),
    );
    controls.lastChild.disabled = !data?.docker || busy;
    header.append(title, controls);
    section.append(header);
    if (error) section.append(el("p", error, "service-error"));
    if (!data) {
      section.append(description(error ? tr("error") : tr("loading")));
      return;
    }
    if (data.engine) {
      const engine = data.engine;
      const panel = el("div", undefined, "engine-panel");
      const controls = el("div", undefined, "service-actions");
      const select = el("select");
      select.id = "docker-engine";
      select.setAttribute("aria-label", t("dockerEngine"));
      const current = engine.automatic ? "auto" : engine.id;
      const updateEngine = async (op, input) => {
        if (busy) return;
        cancelFetch();
        busy = true;
        render();
        try {
          await api("/api/engine/" + op, input);
          error = "";
        } catch (e) {
          error = e.message || tr("failed");
        } finally {
          busy = false;
          if (active()) {
            render();
            if (!error) refresh(true);
          }
        }
      };
      const options = [{ id: "auto", name: t("automatic") }, ...engine.options];
      for (const { id, name } of options) {
        const option = el("option", name);
        option.value = id;
        option.selected = id === current;
        select.append(option);
      }
      select.disabled = busy;
      select.onchange = () => {
        if (!window.confirm(t("switchEngine"))) {
          select.value = current;
          return;
        }
        updateEngine("select", { id: select.value });
      };
      const label = el("label", t("dockerEngine"));
      label.htmlFor = select.id;
      controls.append(label, select, el("strong", engine.name));
      if (engine.limits) {
        const gib = (engine.limits.memory_bytes / 1073741824).toFixed(1);
        controls.append(el("span", engine.limits.cpu + " CPU · " + gib + " GiB"));
      }
      if (!data.docker && engine.can_start) {
        const limits = el("select");
        if (engine.presets?.length) {
          limits.setAttribute("aria-label", t("engineLimits"));
          limits.append(new Option(t("keepLimits"), ""));
          for (const [index, { cpu, memory }] of engine.presets.entries())
            limits.append(new Option(cpu + " CPU / " + memory + " GiB", String(index)));
          limits.disabled = busy;
          controls.append(limits);
        }
        const start = button(t("startEngine"), () => {
          updateEngine("start", limits.value ? engine.presets[limits.value] : {});
        });
        start.disabled = busy;
        controls.append(start);
      }
      panel.append(controls, description(t("volumeHint")));
      section.append(panel);
    }
    if (!data.docker) section.append(el("p", tr("docker"), "service-warning"));
    const grid = el("div", undefined, "services-grid");
    for (const instance of data.instances || []) {
      const card = button("", () => openDetails(instance), "service-card");
      const top = el("div", undefined, "service-card-top");
      const ident = el("div", undefined, "service-ident");
      ident.append(
        el("strong", instance.name),
        el(
          "small",
          `${data.catalog.find((c) => c.kind === instance.kind)?.title || instance.kind} · ${instance.version}`,
        ),
      );
      top.append(
        badge(instance.kind),
        ident,
        el(
          "span",
          status(instance.status),
          `service-status ${instance.status}`,
        ),
      );
      card.append(
        top,
        el("p", `127.0.0.1:${instance.port}`, "service-address"),
      );
      if (instance.error) card.append(el("p", instance.error, "service-error"));
      grid.append(card);
    }
    if (!(data.instances || []).length) {
      const empty = el("div", undefined, "service-empty");
      empty.append(el("strong", tr("empty")), description(tr("hint")));
      if (data.docker) empty.append(button(tr("add"), picker, "primary"));
      grid.append(empty);
    }
    section.append(grid);
    if (data.instances.length) section.append(description(tr("lifetime")));
    if (data.archived?.length) {
      const archive = el("section", undefined, "services-archive");
      archive.append(el("h3", tr("archived")));
      for (const instance of data.archived) {
        const line = el("div", undefined, "service-archive-row");
        const label = el("div");
        label.append(
          el("strong", instance.name),
          description(
            `${instance.kind} · ${instance.version} · ${instance.volume || ""}`,
          ),
        );
        const restore = button(tr("restore"), async () => {
          restore.disabled = true;
          if (!(await act("restore", { id: instance.id })))
            restore.disabled = false;
        });
        restore.disabled = busy || !data.docker;
        line.append(badge(instance.kind), label, restore);
        archive.append(line);
      }
      section.append(archive);
    }
  }
  function pause() {
    paused = true;
    modal?.querySelector(".service-credentials")?.replaceChildren();
    const reveal = modal?.querySelector(".service-reveal");
    if (reveal) reveal.hidden = false;
    cancelFetch();
  }
  function resume() {
    paused = false;
    refresh(true);
  }
  function leave() {
    pause();
    closeModal();
  }
  return { render, leave, resume, pause };
})();
