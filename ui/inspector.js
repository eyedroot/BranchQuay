"use strict";
const inspector = (() => {
  const strings = {
    en: {
      title: "Request details",
      close: "Close",
      overview: "Overview",
      headers: "Headers",
      cookies: "Cookies",
      request: "Request body",
      response: "Response body",
      copy: "Copy cURL",
      copied: "Copied",
      loading: "Loading request…",
      error: "Could not load request.",
      empty: "No data captured.",
      pending: "Request in progress",
      method: "Method",
      path: "Path",
      status: "Status",
      duration: "Duration",
      time: "Time",
      from: "From",
      to: "To",
      size: "Size",
      query: "Query parameters",
      requestHeaders: "Request headers",
      responseHeaders: "Response headers",
      requestCookies: "Request cookies",
      responseCookies: "Response cookies",
      truncated: "Body exceeded the limit or the transfer was interrupted.",
      failed: "Copy failed.",
      capture: "Body capture is disabled.",
      unavailable: "Body was not captured.",
      waiting: "Waiting for response…",
      connection: "Connection details",
      observed: "Connection observed",
      protocol: "Protocol",
      port: "Destination port",
      sourcePort: "Source port",
      connectionState: "State at observation",
      sourceIp: "Source IP",
      targetIp: "Destination IP",
      destinationHost: "Requested host",
      failureStage: "Failure",
      unknown_site: "No registered site",
      start_failed: "Site failed to start",
      upstream_unreachable: "Upstream connection failed",
      tls_handshake: "TLS handshake failed",
      tls_name_mismatch: "TLS destination mismatch",
    },
    ko: {
      title: "요청 상세",
      close: "닫기",
      overview: "개요",
      headers: "헤더",
      cookies: "쿠키",
      request: "요청 본문",
      response: "응답 본문",
      copy: "cURL 복사",
      copied: "복사됨",
      loading: "요청을 불러오는 중…",
      error: "요청을 불러오지 못했습니다.",
      empty: "수집된 데이터가 없습니다.",
      pending: "요청 처리 중",
      method: "메서드",
      path: "경로",
      status: "상태",
      duration: "소요 시간",
      time: "시간",
      from: "출발",
      to: "도착",
      size: "크기",
      query: "쿼리 매개변수",
      requestHeaders: "요청 헤더",
      responseHeaders: "응답 헤더",
      requestCookies: "요청 쿠키",
      responseCookies: "응답 쿠키",
      truncated:
        "본문 크기 제한을 넘었거나 전송이 중단되어 저장하지 않았습니다.",
      failed: "복사하지 못했습니다.",
      capture: "본문 수집이 꺼져 있습니다.",
      unavailable: "본문이 수집되지 않았습니다.",
      waiting: "응답을 기다리는 중…",
      connection: "연결 상세",
      observed: "관측된 연결",
      protocol: "프로토콜",
      port: "대상 포트",
      sourcePort: "출발 포트",
      connectionState: "관측 당시 상태",
      sourceIp: "출발 IP",
      targetIp: "대상 IP",
      destinationHost: "요청 호스트",
      failureStage: "실패 단계",
      unknown_site: "등록된 사이트 없음",
      start_failed: "사이트 시작 실패",
      upstream_unreachable: "업스트림 연결 실패",
      tls_handshake: "TLS 연결 실패",
      tls_name_mismatch: "TLS 연결 주소와 요청 호스트 불일치",
    },
    ja: {
      title: "リクエスト詳細",
      close: "閉じる",
      overview: "概要",
      headers: "ヘッダー",
      cookies: "Cookie",
      request: "リクエスト本文",
      response: "レスポンス本文",
      copy: "cURLをコピー",
      copied: "コピーしました",
      loading: "リクエストを読み込み中…",
      error: "リクエストを読み込めませんでした。",
      empty: "収集されたデータがありません。",
      pending: "処理中",
      method: "メソッド",
      path: "パス",
      status: "ステータス",
      duration: "所要時間",
      time: "時刻",
      from: "送信元",
      to: "送信先",
      size: "サイズ",
      query: "クエリパラメーター",
      requestHeaders: "リクエストヘッダー",
      responseHeaders: "レスポンスヘッダー",
      requestCookies: "リクエストCookie",
      responseCookies: "レスポンスCookie",
      truncated: "本文が上限を超えたか、転送が中断されました。",
      failed: "コピーできませんでした。",
      capture: "本文の収集は無効です。",
      unavailable: "本文は収集されていません。",
      waiting: "レスポンスを待機中…",
      connection: "接続の詳細",
      observed: "観測された接続",
      protocol: "プロトコル",
      port: "宛先ポート",
      sourcePort: "送信元ポート",
      connectionState: "観測時の状態",
      sourceIp: "送信元 IP",
      targetIp: "宛先 IP",
      destinationHost: "リクエストホスト",
      failureStage: "失敗段階",
      unknown_site: "登録済みサイトなし",
      start_failed: "サイト起動失敗",
      upstream_unreachable: "接続先に接続できません",
      tls_handshake: "TLS接続に失敗",
      tls_name_mismatch: "TLS 接続先とリクエスト先の不一致",
    },
  };
  const text = (key) => strings[lang]?.[key] || strings.en[key] || key;
  let current = null,
    tab = "overview",
    item = null,
    request = null,
    paused = false,
    message = "",
    sequence = 0;
  const container = () => document.querySelector("#inspector");
  function cancel() {
    sequence++;
    if (request) request.abort();
    request = null;
  }
  function name(id) {
    return (
      state.projects.find((project) => project.id === id)?.name ||
      (id?.startsWith("unrouted:") ? id.slice(9) : id) || "—"
    );
  }
  function button(label, callback, className) {
    const node = el("button", label, className);
    node.type = "button";
    node.onclick = callback;
    return node;
  }
  function table(rows) {
    const list = el("dl", undefined, "inspector-table");
    for (const [key, value] of rows) {
      const dt = el("dt", String(key));
      const dd = el("dd", value == null || value === "" ? "—" : String(value));
      list.append(dt, dd);
    }
    return list;
  }
  function section(title, rows) {
    const section = el("section", undefined, "inspector-section");
    section.append(el("h3", title));
    if (rows?.length) section.append(table(rows));
    else section.append(el("p", text("empty"), "inspector-empty"));
    return section;
  }
  function safeCurl(data) {
    const target = state.projects.find((p) => p.id === data.to);
    let base;
    try {
      base = new URL(target?.url);
      if (!["http:", "https:"].includes(base.protocol) || !base.hostname.endsWith(".localhost"))
        return null;
      if (data.request_host && new URL(`${data.request_scheme}://${data.request_host}`).origin !== base.origin)
        return null;
    } catch {
      return null;
    }
    const path = (data.path || "/").split("?")[0];
    if (!path.startsWith("/") || path.startsWith("//")) return null;
    const url = new URL(path, base.origin);
    if (url.origin !== base.origin) return null;
    const quote = (value) => "'" + String(value).replace(/'/g, "'\\''") + "'";
    return "curl -X " + quote(data.method || "GET") + " " + quote(url.href);
  }
  function render() {
    const panel = container();
    if (!panel) return;
    panel.hidden = !current;
    panel.replaceChildren();
    if (!current) return;
    const header = el("div", undefined, "inspector-head");
    const title = el("div", undefined, "inspector-heading");
    title.append(
      el("h2", text(item?.kind === "tcp" || item?.kind === "tls" ? "connection" : "title")),
      el(
        "p",
        item
          ? item.kind === "tls"
            ? `TLS · ${item.request_host || "—"}`
            : item.kind === "tcp"
            ? `${item.protocol || "TCP"} :${item.port}`
            : `${item.method} ${item.path}`
          : " ",
        "inspector-subtitle",
      ),
    );
    const close = button("×", closePanel, "inspector-close");
    close.setAttribute("aria-label", text("close"));
    header.append(title, close);
    panel.append(header);
    if (item?.kind === "tls") {
      const body = el("div", undefined, "inspector-content");
      body.append(section(text("connection"), [
        [text("time"), item.at ? new Date(item.at).toLocaleString(lang) : "—"],
        [text("from"), name(item.from)],
        [text("to"), name(item.to)],
        [text("destinationHost"), item.request_host],
        [text("port"), item.port],
        [text("failureStage"), text("tls_handshake")],
      ]));
      panel.append(body);
      return;
    }
    if (item?.kind === "tcp") {
      const body = el("div", undefined, "inspector-content");
      body.append(
        section(text("observed"), [
          [
            text("time"),
            item.at ? new Date(item.at).toLocaleString(lang) : "—",
          ],
          [
            text("from"),
            [
              item.source_project && name(item.source_project),
              item.source_name || item.from,
            ]
              .filter(
                (label, index, labels) =>
                  label && labels.indexOf(label) === index,
              )
              .join(" / "),
          ],
          [
            text("to"),
            [
              item.target_project && name(item.target_project),
              item.target_name || item.to,
            ]
              .filter(
                (label, index, labels) =>
                  label && labels.indexOf(label) === index,
              )
              .join(" / "),
          ],
          [text("sourceIp"), item.source_ip],
          [text("targetIp"), item.target_ip],
          [text("protocol"), item.protocol || "TCP"],
          [text("sourcePort"), item.source_port],
          [text("port"), item.port],
          [text("connectionState"), item.state],
        ]),
      );
      panel.append(body);
      return;
    }
    const tabs = el("div", undefined, "inspector-tabs");
    tabs.setAttribute("role", "tablist");
    for (const key of [
      "overview",
      "headers",
      "cookies",
      "request",
      "response",
    ]) {
      const node = button(
        text(key),
        () => {
          tab = key;
          render();
        },
        "inspector-tab",
      );
      node.setAttribute("role", "tab");
      node.setAttribute("aria-selected", String(tab === key));
      tabs.append(node);
    }
    panel.append(tabs);
    const body = el("div", undefined, "inspector-content");
    panel.append(body);
    if (!item) {
      body.append(el("p", message || text("loading"), "inspector-empty"));
      return;
    }
    if (tab === "overview") {
      const data = item;
      body.append(
        section(text("overview"), [
          [text("method"), data.method],
          [text("path"), data.path],
          [text("status"), data.status || text("pending")],
          [
            text("duration"),
            data.complete ? `${data.duration_ms} ms` : text("pending"),
          ],
          [
            text("time"),
            data.at ? new Date(data.at).toLocaleString(lang) : "—",
          ],
          [text("from"), name(data.from)],
          [text("to"), name(data.to)],
          ...(data.request_host ? [[text("destinationHost"), data.request_host]] : []),
          ...(data.proxy_error ? [[text("failureStage"), text(data.proxy_error)]] : []),
          [
            text("size"),
            `${data.request_bytes ?? 0} B → ${data.response_bytes ?? 0} B`,
          ],
        ]),
      );
      body.append(section(text("query"), data.query));
      if (data.error && !data.proxy_error)
        body.append(el("p", data.error, "inspector-error"));
      const curl = safeCurl(data);
      const copy = button(
        text("copy"),
        async () => {
          try {
            await navigator.clipboard.writeText(curl);
            copy.textContent = text("copied");
          } catch {
            copy.textContent = text("failed");
          }
        },
        "inspector-copy",
      );
      copy.disabled = !curl;
      body.append(copy);
    }
    if (tab === "headers") {
      const filter = (rows) =>
        (rows || []).filter(
          ([key]) => !["cookie", "set-cookie"].includes(key.toLowerCase()),
        );
      body.append(
        section(text("requestHeaders"), filter(item.request_headers)),
        section(text("responseHeaders"), filter(item.response_headers)),
      );
    }
    if (tab === "cookies") {
      const filter = (rows, key) =>
        (rows || []).filter(([name]) => name.toLowerCase() === key);
      body.append(
        section(text("requestCookies"), filter(item.request_headers, "cookie")),
        section(
          text("responseCookies"),
          filter(item.response_headers, "set-cookie"),
        ),
      );
    }
    if (tab === "request" || tab === "response") {
      const value = tab === "request" ? item.request_body : item.response_body;
      const truncated =
        tab === "request" ? item.request_truncated : item.response_truncated;
      if (value == null)
        body.append(
          el(
            "p",
            truncated
              ? text("truncated")
              : !state.capture
                ? text("capture")
                : tab === "response" && !item.complete
                  ? text("waiting")
                  : text("unavailable"),
            "inspector-empty",
          ),
        );
      else {
        const content = el(
          "pre",
          JSON.stringify(JSON.parse(value), null, 2),
          "inspector-body",
        );
        body.append(content);
      }
    }
  }
  async function load() {
    if (!current || paused || !visible()) return;
    cancel();
    const seq = sequence,
      id = current;
    request = new AbortController();
    try {
      const data = await api(
        "/api/traffic/" + encodeURIComponent(id),
        undefined,
        request.signal,
      );
      if (seq !== sequence || id !== current || paused) return;
      item = data;
      message = "";
      render();
    } catch (error) {
      if (seq !== sequence || error.name === "AbortError") return;
      message = `${text("error")} ${error.message || ""}`;
      render();
    } finally {
      if (seq === sequence) request = null;
    }
  }
  function open(id) {
    if (id !== current) {
      cancel();
      current = id;
      item = null;
      tab = "overview";
      message = "";
    }
    paused = false;
    render();
    if (!item?.complete) load();
  }
  function closePanel() {
    cancel();
    current = null;
    item = null;
    message = "";
    render();
  }
  function pause() {
    paused = true;
    cancel();
  }
  function resume() {
    paused = false;
    render();
    if (current && !item?.complete) load();
  }
  function sync() {
    if (current && !paused && !request && !item?.complete) load();
  }
  return {
    open,
    sync,
    close: closePanel,
    pause,
    resume,
    get id() {
      return current;
    },
  };
})();
