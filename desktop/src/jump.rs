use crate::{
    Page, State,
    design::*,
    projects::{instances, matches_query, sites, string},
};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, spacer};
use serde_json::{Value, json};

const LIMIT: usize = 50;

#[derive(Default)]
pub(crate) struct Jump {
    query: TextEdit,
    cursor: usize,
    revision: u64,
    notice: Option<&'static str>,
}

impl Jump {
    // Rune also accesses the text binding for focus and selection changes.
    fn position(&self) -> usize {
        if self.revision == self.query.content_revision() {
            self.cursor
        } else {
            0
        }
    }

    fn select(&mut self, index: usize) {
        self.cursor = index;
        self.revision = self.query.content_revision();
        self.notice = None;
    }
}

struct Match<'a> {
    item: &'a Value,
    service: bool,
    running: bool,
}
impl Match<'_> {
    fn id(&self) -> String {
        let id = string(self.item, "id");
        if self.service {
            format!("service:{id}")
        } else {
            id.to_owned()
        }
    }
    fn rank(&self, s: &State) -> (usize, bool) {
        let recent = if self.service {
            None
        } else {
            s.layout
                .recent_sites
                .iter()
                .position(|id| id == string(self.item, "id"))
        };
        (recent.unwrap_or(usize::MAX), !self.running)
    }
}
fn options(s: &State) -> Vec<Match<'_>> {
    let query = s.jump.query.text.trim().to_lowercase();
    if query.starts_with('>') {
        return Vec::new();
    }
    let mut list: Vec<Match<'_>> = Vec::new();
    for (group, service) in [(sites(s), false), (instances(s), true)] {
        for item in group {
            if item["worker_of"].is_string() || (!query.is_empty() && !matches_query(item, &query))
            {
                continue;
            }
            let candidate = Match {
                item,
                service,
                running: item["running"] == true || item["status"] == "running",
            };
            let rank = candidate.rank(s);
            let at = list.partition_point(|other| other.rank(s) <= rank);
            if at < LIMIT {
                list.insert(at, candidate);
                if list.len() > LIMIT {
                    list.pop();
                }
            }
        }
    }
    list
}
fn more_matches(s: &State) -> bool {
    let query = s.jump.query.text.trim().to_lowercase();
    if query.starts_with('>') {
        return false;
    }
    [sites(s), instances(s)]
        .into_iter()
        .flatten()
        .filter(|item| {
            !item["worker_of"].is_string() && (query.is_empty() || matches_query(item, &query))
        })
        .take(LIMIT + 1)
        .count()
        > LIMIT
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Add,
    Search,
    Logs,
    Settings,
    Services,
    Start,
    Open,
    Environment,
}
impl Command {
    fn key(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Search => "search",
            Self::Logs => "logs",
            Self::Settings => "settings",
            Self::Services => "services",
            Self::Start => "start",
            Self::Open => "open",
            Self::Environment => "environment",
        }
    }
    fn title(self, s: &State) -> &'static str {
        match self {
            Self::Add => s.tr(
                "Add project folder",
                "프로젝트 폴더 추가",
                "プロジェクトフォルダを追加",
            ),
            Self::Search => s.tr("Search requests", "요청 검색", "リクエストを検索"),
            Self::Logs => s.tr("Open current logs", "현재 로그 열기", "現在のログを開く"),
            Self::Settings => s.tr("Open settings", "설정 열기", "設定を開く"),
            Self::Services => s.tr("Manage services", "서비스 관리", "サービスを管理"),
            Self::Start => s.tr(
                "Start current project",
                "현재 프로젝트 실행",
                "現在のプロジェクトを起動",
            ),
            Self::Open => s.tr("Open current URL", "현재 주소 열기", "現在の URL を開く"),
            Self::Environment => s.tr(
                "Edit environment variables",
                "환경 변수 편집",
                "環境変数を編集",
            ),
        }
    }
    fn keywords(self) -> &'static str {
        match self {
            Self::Add => "add project folder 추가 폴더 プロジェクト 追加 フォルダ",
            Self::Search => "search requests traffic 검색 요청 트래픽 検索 リクエスト",
            Self::Logs => "logs log 로그 ログ",
            Self::Settings => "settings preferences 설정 設定",
            Self::Services => "services database 서비스 데이터베이스 サービス",
            Self::Start => "start run 실행 시작 起動",
            Self::Open => "open url browser 주소 열기 브라우저 開く",
            Self::Environment => "environment env variables 환경 변수 環境変数",
        }
    }
}
const COMMANDS: [Command; 8] = [
    Command::Add,
    Command::Search,
    Command::Logs,
    Command::Settings,
    Command::Services,
    Command::Start,
    Command::Open,
    Command::Environment,
];
fn commands(s: &State) -> Vec<Command> {
    let raw = s.jump.query.text.trim().to_lowercase();
    if raw.is_empty() {
        return Vec::new();
    }
    let query = raw.strip_prefix('>').unwrap_or(&raw).trim();
    COMMANDS
        .into_iter()
        .filter(|command| {
            query
                .split_whitespace()
                .all(|word| command.keywords().contains(word))
        })
        .collect()
}
fn trusted_url(site: &Value) -> Option<&str> {
    if site["trusted"] != true {
        return None;
    }
    let value = site["open_url"].as_str().or_else(|| site["url"].as_str())?;
    let parsed = url::Url::parse(value).ok()?;
    (matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some()).then_some(value)
}
fn choose(s: &mut State, id: &str, open: bool) {
    let browser_url = crate::projects::lookup(s, id)
        .and_then(trusted_url)
        .map(str::to_owned);
    if open && browser_url.is_none() {
        s.jump.notice = Some("open-unavailable");
        return;
    }
    s.reveal(id);
    if open && let Some(url) = browser_url {
        s.open_url(&url);
    }
}
fn command(s: &mut State, action: Command) {
    match action {
        Command::Add => {
            s.navigate(Page::Traffic);
            s.pick_folder();
        }
        Command::Search => s.search_requests(),
        Command::Settings => s.navigate(Page::Settings),
        Command::Services => s.navigate(Page::Services),
        Command::Logs => {
            if let Some((id, title)) = s.traffic.log_target(s) {
                s.open_logs(&id, &title);
            } else {
                s.jump.notice = Some("select-project");
            }
        }
        Command::Start | Command::Open | Command::Environment => {
            let site = s
                .traffic
                .node()
                .and_then(|id| crate::projects::lookup(s, id));
            let Some(site) = site else {
                s.jump.notice = Some("select-project");
                return;
            };
            let id = string(site, "id").to_owned();
            let trusted = site["trusted"] == true;
            let running = site["running"] == true;
            let url = trusted_url(site).map(str::to_owned);
            match action {
                Command::Start if running => s.jump.notice = Some("already-running"),
                Command::Start if !trusted => {
                    s.review = Some(id);
                    s.navigate(Page::Trust);
                }
                Command::Start if !s.busy => {
                    s.navigate(Page::Traffic);
                    s.request("start", json!({"id":id}));
                }
                Command::Start => s.jump.notice = Some("busy"),
                Command::Open if trusted && url.is_some() => {
                    s.navigate(Page::Traffic);
                    s.open_url(url.as_deref().unwrap_or_default());
                }
                Command::Open if trusted => s.jump.notice = Some("open-unavailable"),
                Command::Environment if trusted => crate::environment::open(s, &id),
                _ => s.jump.notice = Some("trust-required"),
            }
        }
    }
}
fn notice(s: &State) -> &str {
    match s.jump.notice {
        Some("open-unavailable") => s.tr(
            "A trusted site with an address is required.",
            "신뢰한 사이트와 주소가 필요합니다.",
            "信頼済みサイトとアドレスが必要です。",
        ),
        Some("select-project") => s.tr(
            "Select a project first.",
            "먼저 프로젝트를 선택하세요.",
            "先にプロジェクトを選択してください。",
        ),
        Some("already-running") => s.tr(
            "The project is already running.",
            "이미 실행 중인 프로젝트입니다.",
            "プロジェクトは起動中です。",
        ),
        Some("busy") => s.tr(
            "Wait for the current action to finish.",
            "진행 중인 작업이 끝나면 다시 시도하세요.",
            "現在の操作が終わってから再試行してください。",
        ),
        Some("trust-required") => s.tr(
            "A trusted project is required.",
            "신뢰한 프로젝트가 필요합니다.",
            "信頼済みプロジェクトが必要です。",
        ),
        Some("enter-only") => s.tr(
            "Press Enter to run a command.",
            "명령은 Enter로 실행하세요.",
            "コマンドは Enter で実行してください。",
        ),
        _ => "",
    }
}
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        s.navigate(Page::Traffic);
        s.finish_action(tx);
        return true;
    }
    if !matches!(
        ev.key,
        Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Enter
    ) {
        return false;
    }
    if s.jump.revision != s.jump.query.content_revision() {
        s.jump.select(0);
    }
    let entries = options(s);
    let actions = commands(s);
    let len = (entries.len() + actions.len()).min(LIMIT);
    if len == 0 {
        if ev.key == Key::Enter && ev.mods.cmd {
            s.jump.notice = Some("open-unavailable");
            tx.instant();
        }
        return true;
    }
    let current = s.jump.cursor.min(len - 1);
    let position = match ev.key {
        Key::Up => (current + len - 1) % len,
        Key::Down => (current + 1) % len,
        Key::PageUp => current.saturating_sub(8),
        Key::PageDown => (current + 8).min(len - 1),
        Key::Enter => {
            if current < entries.len() {
                let id = entries[current].id();
                choose(s, &id, ev.mods.cmd);
            } else if ev.mods != rune::Mods::NONE {
                s.jump.notice = Some("enter-only");
            } else {
                command(s, actions[current - entries.len()]);
            }
            s.finish_action(tx);
            return true;
        }
        _ => return false,
    };
    let key = if position < entries.len() {
        format!("palette-{}", entries[position].id())
    } else {
        format!(
            "palette-command-{}",
            actions[position - entries.len()].key()
        )
    };
    tx.scroll_into_view(key);
    s.jump.select(position);
    tx.instant();
    true
}
pub fn view(s: &State, p: Palette) -> El {
    let choices = options(s);
    let actions = commands(s);
    let cursor = s
        .jump
        .position()
        .min((choices.len() + actions.len()).min(LIMIT).saturating_sub(1));
    let mut list = col()
        .key("jump-results")
        .gap(3.)
        .padding(7.)
        .min_h(0.)
        .grow(1.)
        .scroll(ScrollSpec::default());
    if choices.is_empty() && actions.is_empty() {
        list = list.child(
            label(
                s.tr(
                    "No matches",
                    "검색 결과가 없습니다.",
                    "一致する項目がありません。",
                ),
                13.,
                p.muted,
            )
            .wrap()
            .padding(13.),
        );
    }
    for (i, v) in choices.iter().enumerate() {
        let id = v.id();
        let title = crate::projects::display_name(v.item);
        let sub = if v.service {
            format!("{} · 127.0.0.1:{}", string(v.item, "kind"), v.item["port"])
        } else {
            [string(v.item, "branch"), string(v.item, "domain")]
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let selected = cursor == i;
        let foreground = if selected { rune::Color::WHITE } else { p.ink };
        let muted = if selected {
            foreground.alpha(0.82)
        } else {
            p.muted
        };
        list = list.child(
            control_row()
                .key(format!("palette-{id}"))
                .role("button")
                .label(title.to_owned())
                .checked(selected)
                .gap(9.)
                .px(11.)
                .radius(7.)
                .h(54.)
                .fill(if selected { p.accent } else { p.card })
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.jump.select(i);
                    choose(s, &id, false);
                    s.finish_action(tx)
                })
                .child(el().size(7., 7.).radius(4.).fill(if v.running {
                    p.green
                } else {
                    muted.alpha(0.65)
                }))
                .child(
                    col()
                        .gap(3.)
                        .grow(1.)
                        .min_w(0.)
                        .child(bold(title, 14., foreground))
                        .child(label(sub, 12., muted)),
                )
                .child(label(
                    if v.running {
                        s.tr("On", "켜짐", "起動中")
                    } else {
                        s.tr("Off", "꺼짐", "停止中")
                    },
                    12.,
                    muted,
                )),
        );
    }
    for (offset, &action) in actions
        .iter()
        .take(LIMIT.saturating_sub(choices.len()))
        .enumerate()
    {
        let i = choices.len() + offset;
        let selected = cursor == i;
        list = list.child(
            control_row()
                .key(format!("palette-command-{}", action.key()))
                .role("button")
                .checked(selected)
                .label(action.title(s))
                .gap(9.)
                .px(11.)
                .radius(7.)
                .h(42.)
                .fill(if selected { p.accent } else { p.card })
                .w_full()
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.jump.select(i);
                    command(s, action);
                    s.finish_action(tx);
                })
                .child(bold(
                    action.title(s),
                    13.,
                    if selected { rune::Color::WHITE } else { p.ink },
                )),
        );
    }
    if more_matches(s) || choices.len() + actions.len() > LIMIT {
        list = list.child(
            label(
                s.tr(
                    "More results: refine your search.",
                    "결과가 더 있습니다. 검색어를 구체적으로 입력하세요.",
                    "他にも結果があります。検索条件を絞ってください。",
                ),
                12.,
                p.muted,
            )
            .wrap()
            .padding(8.),
        );
    }
    col()
        .fill(p.card)
        .on_key_preview(on_key)
        .child(
            control_row()
                .gap(10.)
                .padding(13.)
                .child(icon("search", 19., p.muted))
                .child(
                    field(
                        "palette-input",
                        &s.jump.query,
                        s.tr(
                            "Site, branch, domain or command",
                            "사이트, 브랜치, 도메인 또는 명령",
                            "サイト、ブランチ、ドメイン、コマンド",
                        ),
                        p,
                        |s| &mut s.jump.query,
                    )
                    .grow(1.),
                )
                .child(button(
                    "palette-commands",
                    s.tr("Commands", "명령", "コマンド"),
                    p,
                    |s| {
                        s.jump.query = TextEdit::new(">");
                        s.jump.select(0);
                        s.next_focus = Some("palette-input");
                    },
                ))
                .child(tool(
                    "close-palette",
                    "close",
                    s.tr("Close", "닫기", "閉じる"),
                    p,
                    |s| s.navigate(Page::Traffic),
                )),
        )
        .child(el().h(1.).fill(p.line))
        .child(list)
        .child(el().h(1.).fill(p.line))
        .child(
            control_row()
                .h(39.)
                .px(15.)
                .child(
                    label(
                        if s.jump.notice.is_some()
                            && s.jump.revision == s.jump.query.content_revision()
                        {
                            notice(s)
                        } else {
                            s.tr(
                                "↑ ↓  Move     ↩  Select     ⌘↩  Open in browser",
                                "↑ ↓  이동     ↩  선택     ⌘↩  브라우저로 열기",
                                "↑ ↓  移動     ↩  選択     ⌘↩  ブラウザで開く",
                            )
                        },
                        12.,
                        p.muted,
                    )
                    .grow(1.)
                    .min_w(0.),
                )
                .child(spacer())
                .child(label("Esc", 12., p.muted)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn jump_prioritizes_running_sites_and_search_includes_stopped_worktrees() {
        let mut s = State {
            snapshot: json!({"projects":[{"id":"off","name":"Studio","branch":"topic","running":false},{"id":"on","name":"Studio","branch":"main","running":true,"url":"https://studio.localhost:47832"}]}),
            ..Default::default()
        };
        assert_eq!(
            options(&s).iter().map(Match::id).collect::<Vec<_>>(),
            ["on", "off"]
        );
        s.jump.query = TextEdit::new("Studio");
        let entries = options(&s);
        assert_eq!(entries[0].id(), "on");
        assert_eq!(entries[1].id(), "off");
        s.jump.query = TextEdit::new("topic");
        assert_eq!(options(&s)[0].id(), "off");
    }

    #[test]
    fn search_excludes_workers_and_finds_stopped_projects() {
        let mut s = State {
            snapshot: json!({"projects":[
                {"id":"app","name":"Example","running":false},
                {"id":"job","name":"Example worker","worker_of":"app"}
            ]}),
            ..Default::default()
        };
        s.jump.query = TextEdit::new("example");
        let choices = options(&s);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].id(), "app");
    }

    #[test]
    fn recent_items_precede_running_and_results_are_bounded() {
        let mut s = State {
            snapshot: json!({"projects":(0..70).map(|i| json!({"id":format!("p{i}"),"name":format!("Site {i}"),"running":i == 1})).collect::<Vec<_>>()}),
            ..Default::default()
        };
        s.layout.recent_sites = vec!["p69".into()];
        let choices = options(&s);
        assert_eq!(choices.len(), LIMIT);
        assert_eq!(choices[0].id(), "p69");
        assert_eq!(choices[1].id(), "p1");
        assert!(more_matches(&s));
    }

    #[test]
    fn command_search_supports_prefix_and_natural_keywords() {
        let mut s = State::default();
        s.jump.query = TextEdit::new(">");
        assert_eq!(commands(&s).len(), 8);
        s.jump.query = TextEdit::new("요청 검색");
        assert_eq!(commands(&s), [Command::Search]);
        s.jump.query = TextEdit::new(">environment");
        assert_eq!(commands(&s), [Command::Environment]);
    }

    #[test]
    fn browser_urls_require_trust_and_http_scheme() {
        assert_eq!(
            trusted_url(&json!({"trusted":false,"url":"https://a.localhost"})),
            None
        );
        assert_eq!(
            trusted_url(&json!({"trusted":true,"url":"file:///tmp/x"})),
            None
        );
        assert_eq!(
            trusted_url(&json!({"trusted":true,"url":"https://a.localhost"})),
            Some("https://a.localhost")
        );
    }

    #[test]
    fn keyboard_navigation_ignores_hover_and_commands_require_plain_enter() {
        use rune::{Env, Runtime};
        let mut state = State::default();
        state.navigate(Page::Jump);
        state.jump.query = TextEdit::new(">");
        let mut runtime = Runtime::new(
            state,
            crate::view,
            (1280., 820.),
            Env {
                system_dark: false,
                scale: 2.,
            },
        );
        runtime.frame(0.);
        let (x, y) = runtime
            .find("palette-command-settings")
            .expect("settings command");
        runtime.pointer_move(x, y);
        runtime.frame(0.05);
        assert_eq!(runtime.state.jump.cursor, 0);
        runtime.update(|s, tx| {
            let event = KeyEvent {
                key: Key::Down,
                mods: rune::Mods::NONE,
            };
            for _ in 0..3 {
                on_key(s, &event, tx);
            }
        });
        assert_eq!(runtime.state.jump.cursor, 3);
        runtime.update(|s, tx| {
            let event = KeyEvent {
                key: Key::Enter,
                mods: rune::Mods::CMD,
            };
            on_key(s, &event, tx);
        });
        assert_eq!(runtime.state.jump.notice, Some("enter-only"));
        assert_eq!(runtime.state.page, Page::Jump);
        runtime.update(|s, tx| {
            let event = KeyEvent {
                key: Key::Enter,
                mods: rune::Mods::NONE,
            };
            on_key(s, &event, tx);
        });
        assert_eq!(runtime.state.page, Page::Settings);
    }

    #[test]
    fn clicking_a_command_executes_it() {
        use rune::{Env, Runtime};
        let mut state = State::default();
        state.navigate(Page::Jump);
        state.jump.query = TextEdit::new(">settings");
        let mut runtime = Runtime::new(
            state,
            crate::view,
            (1280., 820.),
            Env {
                system_dark: false,
                scale: 2.,
            },
        );
        runtime.frame(0.);
        let (x, y) = runtime
            .find("palette-command-settings")
            .expect("settings command");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.05);
        assert_eq!(runtime.state.page, Page::Settings);
    }

    #[test]
    fn commands_enforce_project_trust() {
        let mut s = State {
            snapshot: json!({"projects":[{"id":"a","name":"App","trusted":false,"running":false,"url":"http://a.localhost"}]}),
            ..Default::default()
        };
        s.traffic.set_node(Some("a"));
        command(&mut s, Command::Environment);
        assert_eq!(s.jump.notice, Some("trust-required"));
        command(&mut s, Command::Open);
        assert_eq!(s.jump.notice, Some("trust-required"));
        command(&mut s, Command::Start);
        assert_eq!(s.page, Page::Trust);
        assert_eq!(s.review.as_deref(), Some("a"));
    }
}
