use crate::{State, design::*};
use rune::{El, ScrollSpec, TextEdit, col, el, row, text};
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct Services {
    data: Value,
    selected: Option<String>,
    created: Option<String>,
    screen: Screen,
    secrets: Option<Value>,
    awaiting_credentials: bool,
    search: TextEdit,
    name: TextEdit,
    port: TextEdit,
    web_port: TextEdit,
    version: String,
    kind: String,
    confirm_remove: bool,
}
#[derive(Default, PartialEq)]
enum Screen {
    #[default]
    Detail,
    Catalog,
    Configure,
}
impl Services {
    pub(crate) fn data(&self) -> &Value {
        &self.data
    }
    pub(crate) fn select(&mut self, id: &str) {
        self.leave();
        self.selected = Some(id.to_owned());
    }
    pub(crate) fn catalog(&mut self) {
        self.leave();
        self.screen = Screen::Catalog;
        self.search = TextEdit::default();
    }
    pub fn changed(&self, value: &Value) -> bool {
        self.created.is_some() || &self.data != value
    }
    pub(crate) fn receive(&mut self, op: &str, value: Value) {
        match op {
            "services/list" => {
                let active = items(&value, "instances");
                let created = self
                    .created
                    .take()
                    .and_then(|name| active.iter().find(|v| v["name"] == name));
                if created.is_some()
                    || !active
                        .iter()
                        .any(|i| i["id"].as_str() == self.selected.as_deref())
                {
                    self.conceal();
                    self.confirm_remove = false;
                    self.selected = created
                        .or_else(|| active.first())
                        .and_then(|v| v["id"].as_str().map(str::to_owned));
                }
                self.data = value;
            }
            "services/credentials" if self.awaiting_credentials => {
                self.secrets = Some(value);
                self.awaiting_credentials = false;
            }
            "services/create" | "services/remove" | "services/restore" => {
                if op == "services/create" {
                    self.created = Some(self.name.text.trim().to_owned());
                }
                self.leave();
            }
            _ => {}
        }
    }
    pub fn conceal(&mut self) {
        self.secrets = None;
        self.awaiting_credentials = false;
    }
    pub(crate) fn leave(&mut self) {
        self.conceal();
        self.screen = Screen::Detail;
        self.confirm_remove = false;
    }
    pub(crate) fn escape(&mut self) -> bool {
        if self.secrets.is_some() || self.awaiting_credentials {
            self.secrets = None;
            self.awaiting_credentials = false;
            return true;
        }
        if self.confirm_remove {
            self.confirm_remove = false;
            return true;
        }
        if self.screen != Screen::Detail {
            self.screen = Screen::Detail;
            return true;
        }
        false
    }
    pub(crate) fn starting(&self) -> bool {
        self.data["instances"]
            .as_array()
            .is_some_and(|a| a.iter().any(|i| i["status"] == "starting"))
    }
}
fn value(v: &Value, key: &str) -> String {
    match &v[key] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => "—".into(),
    }
}
fn name(s: &mut State) -> &mut TextEdit {
    &mut s.services.name
}
fn port(s: &mut State) -> &mut TextEdit {
    &mut s.services.port
}
fn web_port(s: &mut State) -> &mut TextEdit {
    &mut s.services.web_port
}
fn search(s: &mut State) -> &mut TextEdit {
    &mut s.services.search
}
fn items<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn proposed(data: &Value, kind: &str) -> String {
    let used = items(data, "instances")
        .iter()
        .chain(items(data, "archived"))
        .map(|v| value(v, "name").to_lowercase())
        .collect::<Vec<_>>();
    let mut candidate = kind.to_owned();
    let mut n = 2;
    while used.contains(&candidate.to_lowercase()) {
        candidate = format!("{kind}-{n}");
        n += 1;
    }
    candidate
}
pub(crate) fn status_text(s: &State, status: &str) -> String {
    match status {
        "running" => s.tr("Running", "실행 중", "実行中"),
        "stopped" => s.tr("Stopped", "중지됨", "停止中"),
        "starting" => s.tr("Starting", "시작 중", "起動中"),
        "missing" => s.tr("Missing", "없음", "見つかりません"),
        "error" => s.tr("Error", "오류", "エラー"),
        _ => s.tr("Unknown", "알 수 없음", "不明"),
    }
    .into()
}
fn mark(kind: &str, p: Palette) -> El {
    let (glyph, color) = match kind {
        "redis" | "valkey" | "memcached" => ("server", p.red),
        "mailpit" => ("mail", p.green),
        "rabbitmq" => ("traffic", p.orange),
        "mongo" => ("database", p.green),
        "mysql" | "mariadb" | "clickhouse" => ("database", p.orange),
        _ => ("database", p.accent),
    };
    el().size(34., 34.)
        .radius(9.)
        .center()
        .fill(color.alpha(0.12))
        .child(
            crate::technology::logo(kind, 20., p.dark, 1.)
                .unwrap_or_else(|| icon(glyph, 19., color)),
        )
}

fn category(s: &State, kind: &str) -> &'static str {
    match kind {
        "cache" => s.tr("Cache", "캐시", "キャッシュ"),
        "queue" => s.tr("Queue", "메시지 큐", "キュー"),
        "mail" => s.tr("Email", "메일", "メール"),
        _ => s.tr("Database", "데이터베이스", "データベース"),
    }
}

fn property(key: &str, title: &str, content: String, p: Palette, s: &State) -> El {
    let display = content.clone();
    row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(label(title, 12., p.muted).w(120.))
        .child(
            text(display)
                .font(code_style(12.5))
                .color(p.ink)
                .w(0.)
                .grow(1.)
                .wrap()
                .wrap_anywhere()
                .selectable(true),
        )
        .child(button(
            format!("copy-{key}"),
            s.tr("Copy", "복사", "コピー"),
            p,
            move |s| s.copy(&content),
        ))
}

fn menu(s: &State, p: Palette, width: f32) -> El {
    let services = &s.services;
    let mut menu = col()
        .w(width)
        .h_full()
        .px(12.)
        .py(15.)
        .gap(7.)
        .fill(p.card)
        .scroll(ScrollSpec::default());
    let heading = row()
        .center_y()
        .gap(7.)
        .child(bold(
            s.tr("Instances", "인스턴스", "インスタンス"),
            13.,
            p.muted,
        ))
        .child(rune::spacer())
        .child(tool(
            "service-add",
            "plus",
            s.tr("Add service", "서비스 추가", "サービスを追加"),
            p,
            |s| {
                s.services.catalog();
            },
        ));
    menu = menu.child(heading);
    for instance in items(&services.data, "instances") {
        let id = value(instance, "id");
        let selected = services.screen == Screen::Detail && services.selected.as_ref() == Some(&id);
        let title = value(instance, "name");
        let status = value(instance, "status");
        let tint = match status.as_str() {
            "running" => p.green,
            "starting" => p.orange,
            "error" | "missing" => p.red,
            _ => p.muted,
        };
        let line = row()
            .key(format!("service-{id}"))
            .h(54.)
            .w_full()
            .px(9.)
            .radius(9.)
            .gap(9.)
            .center_y()
            .role("button")
            .label(title.clone())
            .focusable(true)
            .checked(selected)
            .fill(if selected { p.soft } else { p.card })
            .hover(p.hover)
            .child(mark(&value(instance, "kind"), p))
            .child(
                col()
                    .gap(3.)
                    .w(0.)
                    .grow(1.)
                    .child(bold(title, 13., p.ink))
                    .child(
                        row()
                            .center_y()
                            .gap(5.)
                            .child(el().size(6., 6.).radius(3.).fill(tint))
                            .child(label(
                                format!(
                                    "{}  ·  {}",
                                    status_text(s, &status),
                                    value(instance, "port")
                                ),
                                11.5,
                                p.muted,
                            )),
                    ),
            )
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                tx.instant();
                s.services.select(&id);
            });
        menu = menu.child(line);
    }
    if items(&services.data, "instances").is_empty() {
        menu = menu.child(
            label(
                s.tr("No instances", "인스턴스 없음", "インスタンスなし"),
                12.,
                p.muted,
            )
            .px(5.),
        );
    }
    if !items(&services.data, "archived").is_empty() {
        menu = menu.child(el().h(12.)).child(bold(
            s.tr("Archived", "보관됨", "アーカイブ済み"),
            12.,
            p.muted,
        ));
    }
    for archived in items(&services.data, "archived") {
        let id = value(archived, "id");
        let mut item = row()
            .gap(6.)
            .h(35.)
            .center_y()
            .child(label(value(archived, "name"), 12.5, p.ink).w(0.).grow(1.));
        if services.data["docker"] == true && !s.busy {
            item = item.child(button(
                format!("restore-{id}"),
                s.tr("Restore", "복원", "復元"),
                p,
                move |s| {
                    s.services.selected = Some(id.clone());
                    s.request("services/restore", json!({"id":id}));
                },
            ));
        }
        menu = menu.child(item);
    }
    menu
}

fn catalog(s: &State, p: Palette, width: f32) -> El {
    let services = &s.services;
    let mut main = col()
        .key("catalog")
        .gap(14.)
        .child(bold(
            s.tr("Add service", "서비스 추가", "サービスを追加"),
            20.,
            p.ink,
        ))
        .child(label(
            s.tr(
                "Choose an image to run locally with Docker.",
                "Docker에서 로컬로 실행할 이미지를 선택하세요.",
                "Docker でローカル実行するイメージを選択してください。",
            ),
            13.,
            p.muted,
        ))
        .child(field(
            "service-search",
            &services.search,
            s.tr("Search services", "서비스 검색", "サービスを検索"),
            p,
            search,
        ));
    let query = services.search.text.trim().to_lowercase();
    let mut tiles = row().gap(10.);
    let columns = if width >= 720. { 3 } else { 2 };
    let tile_w = (width - (columns - 1) as f32 * 10.) / columns as f32;
    let mut count = 0;
    for entry in items(&services.data, "catalog") {
        let kind = value(entry, "kind");
        let title = value(entry, "title");
        let category = category(s, &value(entry, "category"));
        if !format!("{title} {kind} {category}")
            .to_lowercase()
            .contains(&query)
        {
            continue;
        }
        let version = entry["versions"][0].as_str().unwrap_or("").to_owned();
        let tile = row()
            .key(format!("catalog-{kind}"))
            .role("button")
            .focusable(true)
            .label(title.clone())
            .h(76.)
            .w(tile_w)
            .px(13.)
            .gap(10.)
            .radius(11.)
            .fill(p.card)
            .border(1., p.line)
            .hover(p.soft)
            .center_y()
            .child(mark(&kind, p))
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .gap(5.)
                    .child(bold(title, 14., p.ink))
                    .child(label(
                        format!("{category}  ·  {}", value(entry, "port")),
                        11.5,
                        p.muted,
                    )),
            )
            .child(icon("chevron", 13., p.muted))
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                tx.instant();
                let svc = &mut s.services;
                svc.name = TextEdit::new(proposed(&svc.data, &kind));
                svc.port = TextEdit::new("0");
                svc.web_port = TextEdit::new("0");
                svc.version = version.clone();
                svc.kind = kind.clone();
                svc.screen = Screen::Configure;
            });
        tiles = tiles.child(tile);
        count += 1;
        if count % columns == 0 {
            main = main.child(tiles);
            tiles = row().gap(10.);
        }
    }
    if count % columns != 0 {
        main = main.child(tiles);
    }
    if count == 0 {
        main = main.child(label(
            s.tr(
                "No matching services",
                "일치하는 서비스가 없습니다",
                "該当するサービスはありません",
            ),
            13.,
            p.muted,
        ));
    }
    main
}

fn submit(s: &mut State) {
    let form = &s.services;
    let name = form.name.text.trim();
    let port = form.port.text.trim().parse::<u16>();
    let web = form.web_port.text.trim().parse::<u16>();
    let valid = !name.is_empty()
        && name.len() <= 48
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
    match (valid, port, web) {
        (true, Ok(port), Ok(web)) if port == 0 || web != port => {
            s.request("services/create",json!({"name":name,"kind":form.kind,"version":form.version,"port":port,"web_port":web}));
        }
        _ => s.error(
            s.tr(
                "Check the name and ports.",
                "이름과 포트를 확인해 주세요.",
                "名前とポートを確認してください。",
            )
            .into(),
        ),
    }
}

fn configure(s: &State, p: Palette) -> El {
    let form = &s.services;
    let Some(entry) = items(&form.data, "catalog")
        .iter()
        .find(|i| i["kind"] == form.kind)
    else {
        return button("service-back", s.tr("Back", "뒤로", "戻る"), p, |s| {
            s.services.screen = Screen::Catalog
        });
    };
    let mut versions = row().center_y().gap(3.);
    for version in items(entry, "versions").iter().filter_map(Value::as_str) {
        let v = version.to_owned();
        versions = versions.child(choice(
            format!("version-{v}"),
            v.clone(),
            v == form.version,
            p,
            move |s| s.services.version = v.clone(),
        ));
    }
    let mut config = group(p)
        .child(bold(s.tr("Name", "이름", "名前"), 12., p.muted))
        .child(field(
            "service-name",
            &form.name,
            s.tr("Instance name", "인스턴스 이름", "インスタンス名"),
            p,
            name,
        ))
        .child(el().h(1.).fill(p.line))
        .child(
            row()
                .center_y()
                .child(label(s.tr("Version", "버전", "バージョン"), 13., p.ink))
                .child(rune::spacer())
                .child(versions),
        )
        .child(mono(
            format!("{}:{}", value(entry, "image"), form.version),
            12.,
            p.muted,
        ))
        .child(el().h(1.).fill(p.line))
        .child(
            row()
                .center_y()
                .child(label(
                    s.tr("Local port", "로컬 포트", "ローカルポート"),
                    13.,
                    p.ink,
                ))
                .child(rune::spacer())
                .child(field("service-port", &form.port, "0", p, port).w(116.)),
        );
    if entry["web_port"].is_number() {
        config = config.child(
            row()
                .center_y()
                .child(label(
                    s.tr("Web UI port", "웹 UI 포트", "Web UI ポート"),
                    13.,
                    p.ink,
                ))
                .child(rune::spacer())
                .child(field("service-web-port", &form.web_port, "0", p, web_port).w(116.)),
        );
    }
    let mut layout = col()
        .key("configuration")
        .gap(16.)
        .child(
            row()
                .gap(10.)
                .center_y()
                .child(tool(
                    "service-back",
                    "back",
                    s.tr("Back", "뒤로", "戻る"),
                    p,
                    |s| s.services.screen = Screen::Catalog,
                ))
                .child(mark(&form.kind, p))
                .child(bold(value(entry, "title"), 19., p.ink)),
        )
        .child(config)
        .child(label(
            s.tr(
                "Use 0 to assign a free local port.",
                "0을 입력하면 사용 가능한 로컬 포트를 배정합니다.",
                "0 を入力すると空きポートが割り当てられます。",
            ),
            12.,
            p.muted,
        ));
    let message = if entry["persistent"] == true {
        s.tr(
            "Data is kept in a named Docker volume.",
            "데이터를 Docker 볼륨에 보관합니다.",
            "データは Docker の名前付きボリュームに保存されます。",
        )
    } else {
        s.tr(
            "Removing this container also removes its data.",
            "컨테이너를 삭제하면 데이터도 삭제됩니다.",
            "コンテナを削除するとデータも削除されます。",
        )
    };
    layout = layout.child(label(message, 12., p.muted));
    if !s.busy && form.data["docker"] == true {
        layout = layout.child(row().child(rune::spacer()).child(primary(
            "service-create",
            s.tr("Create and start", "생성하고 시작", "作成して起動"),
            p,
            submit,
        )));
    }
    layout
}

fn detail(s: &State, p: Palette, item: &Value) -> El {
    let svc = &s.services;
    let id = value(item, "id");
    let kind = value(item, "kind");
    let spec = items(&svc.data, "catalog")
        .iter()
        .find(|v| v["kind"] == kind);
    let title = spec
        .map(|v| value(v, "title"))
        .unwrap_or_else(|| kind.clone());
    let status = value(item, "status");
    let running = status == "running";
    let can_modify = !s.busy && svc.data["docker"] == true && status != "starting";
    let mut header = row()
        .key("service-header")
        .gap(10.)
        .center_y()
        .child(mark(&kind, p))
        .child(
            col()
                .w(0.)
                .grow(1.)
                .gap(4.)
                .child(bold(value(item, "name"), 19., p.ink))
                .child(label(
                    format!(
                        "{}  {}  ·  {}",
                        title,
                        value(item, "version"),
                        status_text(s, &status)
                    ),
                    12.,
                    p.muted,
                )),
        );
    if running && let Some(port) = item["web_port"].as_u64().filter(|v| *v > 0) {
        header = header.child(button(
            "service-web",
            s.tr("Web UI", "웹 UI", "Web UI"),
            p,
            move |s| s.open_url(&format!("http://127.0.0.1:{port}")),
        ));
    }
    if can_modify {
        let instance = id.clone();
        let (op, action) = if running {
            ("services/stop", s.tr("Stop", "중지", "停止"))
        } else {
            ("services/start", s.tr("Start", "시작", "起動"))
        };
        header = header.child(primary("service-toggle", action, p, move |s| {
            s.request(op, json!({"id":instance}))
        }));
    }
    let mut connection = group(p)
        .key("connection")
        .child(property(
            "local",
            s.tr("Local address", "로컬 주소", "ローカルアドレス"),
            format!("127.0.0.1:{}", value(item, "port")),
            p,
            s,
        ))
        .child(property(
            "container",
            s.tr(
                "Container address",
                "컨테이너 접속 주소",
                "コンテナのアドレス",
            ),
            format!("{}:{}", value(item, "name"), value(item, "internal_port")),
            p,
            s,
        ))
        .child(property(
            "network",
            s.tr("Docker network", "Docker 네트워크", "Docker ネットワーク"),
            value(item, "network"),
            p,
            s,
        ));
    if let Some(volume) = item["volume"].as_str() {
        connection = connection.child(property(
            "volume",
            s.tr("Data volume", "데이터 볼륨", "データボリューム"),
            volume.into(),
            p,
            s,
        ));
    }
    if item["auth"] == true {
        if let Some(credentials) = &svc.secrets {
            for (key, title) in [
                ("username", s.tr("Username", "사용자 이름", "ユーザー名")),
                ("password", s.tr("Password", "비밀번호", "パスワード")),
                ("database", s.tr("Database", "데이터베이스", "データベース")),
            ] {
                if let Some(v) = credentials[key].as_str().filter(|v| !v.is_empty()) {
                    connection = connection.child(property(key, title, v.to_owned(), p, s));
                }
            }
            connection = connection.child(button(
                "hide-credentials",
                s.tr("Hide credentials", "인증 정보 숨기기", "認証情報を隠す"),
                p,
                |s| s.services.conceal(),
            ));
        } else if !s.busy {
            let instance = id.clone();
            connection = connection.child(button(
                "show-credentials",
                s.tr("Show credentials", "인증 정보 보기", "認証情報を表示"),
                p,
                move |s| {
                    s.services.awaiting_credentials = true;
                    s.request("services/credentials", json!({"id":instance}));
                },
            ));
        }
    }
    let mut detail = col()
        .key(format!("instance-{id}"))
        .gap(14.)
        .child(header)
        .child(el().h(5.))
        .child(bold(s.tr("Connection", "연결", "接続"), 14., p.ink))
        .child(connection)
        .child(label(
            s.tr(
                "Containers continue running after you quit the app.",
                "앱을 종료해도 인스턴스는 계속 실행됩니다.",
                "アプリを終了してもコンテナは動作し続けます。",
            ),
            12.,
            p.muted,
        ));
    if let Some(error) = item["error"].as_str() {
        detail = detail.child(text(error.to_owned()).color(p.red).wrap());
    }
    if can_modify {
        let keep = item["volume"].is_string();
        let archive = if keep {
            s.tr("Archive", "보관", "アーカイブ")
        } else {
            s.tr("Remove", "삭제", "削除")
        };
        if svc.confirm_remove {
            let caution = if keep {
                s.tr(
                    "Archive this container and keep its volume and credentials?",
                    "볼륨과 인증 정보를 남기고 컨테이너를 보관할까요?",
                    "ボリュームと認証情報を残してコンテナをアーカイブしますか？",
                )
            } else {
                s.tr(
                    "Remove this service and its data?",
                    "이 서비스와 데이터를 삭제할까요?",
                    "このサービスとデータを削除しますか？",
                )
            };
            detail = detail.child(
                group(p)
                    .key("archive-review")
                    .child(text(caution).color(p.ink).wrap())
                    .child(
                        row()
                            .gap(8.)
                            .child(rune::spacer())
                            .child(button(
                                "service-cancel-remove",
                                s.tr("Cancel", "취소", "キャンセル"),
                                p,
                                |s| s.services.confirm_remove = false,
                            ))
                            .child(danger("service-confirm-remove", archive, p, move |s| {
                                s.request("services/remove", json!({"id":id}))
                            })),
                    ),
            );
        } else {
            detail = detail.child(row().key("archive-actions").child(rune::spacer()).child(
                danger("service-remove", archive, p, |s| {
                    s.services.confirm_remove = true
                }),
            ));
        }
    }
    detail
}

pub(crate) fn view(s: &State, p: Palette, width: f32) -> El {
    let svc = &s.services;
    let menu_w = if width > 900. { 237. } else { 194. };
    let content_w = (width - menu_w - 41.).min(820.);
    if svc.data.is_null() {
        return col().center().child(label(
            s.tr(
                "Loading services…",
                "서비스 불러오는 중…",
                "サービスを読み込み中…",
            ),
            13.,
            p.muted,
        ));
    }
    let mut main = col().gap(16.).w(content_w);
    if svc.data["docker"] != true {
        main = main.child(
            text(s.tr(
                "Docker is unavailable. Start Docker to manage services.",
                "Docker에 연결할 수 없습니다. Docker를 실행해 주세요.",
                "Docker に接続できません。Docker を起動してください。",
            ))
            .color(p.orange)
            .wrap(),
        );
    }
    let selected = items(&svc.data, "instances")
        .iter()
        .find(|i| i["id"].as_str() == svc.selected.as_deref());
    let body = match (&svc.screen, selected) {
        (Screen::Configure, _) => configure(s, p),
        (Screen::Detail, Some(instance)) => detail(s, p, instance),
        _ => catalog(s, p, content_w),
    };
    main = main.child(body);
    row()
        .child(menu(s, p, menu_w).key("instance-list"))
        .child(el().key("instance-border").w(1.).fill(p.line))
        .child(
            col()
                .key("instance-panel")
                .scroll(ScrollSpec::default())
                .grow(1.)
                .min_w(0.)
                .w(0.)
                .py(23.)
                .child(
                    row()
                        .w_full()
                        .child(rune::spacer())
                        .child(main)
                        .child(rune::spacer()),
                ),
        )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unique_names_include_archived_case_insensitively() {
        let d = json!({"instances":[{"name":"redis"}],"archived":[{"name":"Redis-2"}]});
        assert_eq!(proposed(&d, "redis"), "redis-3");
    }
    #[test]
    fn leaving_discards_credentials_and_late_response() {
        let mut s = Services {
            awaiting_credentials: true,
            ..Default::default()
        };
        s.leave();
        s.receive("services/credentials", json!({"password":"secret"}));
        assert!(s.secrets.is_none());
    }
    #[test]
    fn starting_tracks_list() {
        let mut s = Services::default();
        s.receive(
            "services/list",
            json!({"instances":[{"status":"starting"}]}),
        );
        assert!(s.starting());
        s.receive("services/list", json!({"instances":[{"status":"running"}]}));
        assert!(!s.starting());
    }
}
