use crate::{Page, State, design::*, environment, settings};
use rune::present::{PopulatedRange, RetainedLayerId, RetainedLayerSpec, ScrollConfig};
use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, spacer, text};
use serde_json::{Value, json};
use std::{collections::BTreeMap, rc::Rc};

#[derive(Default)]
struct Log {
    id: String,
    title: String,
    text: String,
}

pub(crate) struct Projects {
    search: TextEdit,
    folder: String,
    path: TextEdit,
    depth: usize,
    removing: Option<String>,
    log: Option<Log>,
}

impl Default for Projects {
    fn default() -> Self {
        Self {
            search: TextEdit::default(),
            folder: String::new(),
            path: TextEdit::default(),
            depth: 2,
            removing: None,
            log: None,
        }
    }
}
impl Projects {
    #[cfg(test)]
    pub fn find(&mut self, query: &str) {
        self.search = TextEdit::new(query);
    }
    pub fn picked(&mut self, path: String) {
        self.path = TextEdit::new(path);
    }
    pub fn reset_search(&mut self) {
        self.search = TextEdit::default();
        self.folder.clear();
    }
    pub fn reconcile_roots(&mut self, roots: &Value) {
        if !self.folder.is_empty()
            && roots.as_array().is_some_and(|paths| {
                paths.len() < 2 || !paths.iter().any(|root| root["path"] == self.folder)
            })
        {
            self.folder.clear();
        }
    }
    pub fn begin_log(&mut self, id: &str, title: &str) {
        self.log = Some(Log {
            id: id.into(),
            title: title.into(),
            text: String::new(),
        });
    }
    pub fn log_id(&self) -> Option<&str> {
        self.log.as_ref().map(|log| log.id.as_str())
    }
    pub fn logs(&mut self, id: &str, value: Value) -> bool {
        let Some(log) = self.log.as_mut().filter(|v| v.id == id) else {
            return false;
        };
        let incoming = string(&value, "logs");
        if log.text == incoming {
            return false;
        }
        log.text = incoming.to_string();
        true
    }
    pub fn end_log(&mut self) {
        self.log = None;
    }
    pub fn dismiss(&mut self) {
        self.removing = None;
    }
    pub fn escape(&mut self) -> bool {
        self.removing.take().is_some()
    }
}

pub(crate) fn string<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
pub(crate) fn sites(s: &State) -> &[Value] {
    s.snapshot["projects"].as_array().map_or(&[], Vec::as_slice)
}
pub(crate) fn instances(s: &State) -> &[Value] {
    s.services.data()["instances"]
        .as_array()
        .map_or(&[], Vec::as_slice)
}
pub(crate) fn lookup<'a>(s: &'a State, id: &str) -> Option<&'a Value> {
    sites(s).iter().find(|site| site["id"] == id)
}
pub(crate) fn display_name(site: &Value) -> &str {
    site["worktree_group"]
        .as_str()
        .unwrap_or_else(|| string(site, "name"))
}
pub(crate) fn matches_query(p: &Value, query: &str) -> bool {
    query.split_whitespace().all(|token| {
        [
            "name",
            "worktree_group",
            "path",
            "framework",
            "branch",
            "domain",
            "id",
            "kind",
        ]
        .iter()
        .any(|k| string(p, k).to_lowercase().contains(token))
    })
}
fn inside(site: &Value, folder: &str) -> bool {
    let path = string(site, "path");
    folder.is_empty()
        || site["linked_roots"]
            .as_array()
            .is_some_and(|roots| roots.iter().any(|root| root == folder))
        || path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|s| s.starts_with('/'))
}
fn joined(v: &Value, key: &str, sep: &str) -> String {
    v[key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(sep)
        })
        .unwrap_or_default()
}
fn path(s: &mut State) -> &mut TextEdit {
    &mut s.projects.path
}
fn search(s: &mut State) -> &mut TextEdit {
    &mut s.projects.search
}
pub fn folder(s: &mut State) {
    s.navigate(Page::Settings);
    s.settings = settings::Tab::Folders;
}

#[derive(Debug)]
enum Entry {
    Heading(String, usize),
    Site(usize),
    Service(usize),
}
impl Entry {
    fn height(&self, s: &State) -> f32 {
        let extra = s.layout.font_size.saturating_sub(13) as f32;
        match self {
            Self::Heading(..) if s.layout.dense => 25. + extra,
            Self::Heading(..) => 31.,
            _ if s.layout.dense => 45. + extra * 2.5,
            _ => 57. + extra,
        }
    }
    fn key(&self, s: &State) -> String {
        match self {
            Entry::Heading(title, _) => format!("group-{title}"),
            Entry::Site(index) => format!("project-{}", string(&sites(s)[*index], "id")),
            Entry::Service(index) => format!("backing-{}", string(&instances(s)[*index], "id")),
        }
    }
}
fn entries(s: &State, compact: bool) -> Vec<Entry> {
    let query = s.projects.search.text.to_lowercase();
    let mut running = vec![];
    let mut groups: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for (index, site) in sites(s).iter().enumerate() {
        if site["worker_of"].is_string()
            || !matches_query(site, &query)
            || !inside(site, &s.projects.folder)
        {
            continue;
        }
        if site["running"] == true {
            running.push(Entry::Site(index));
        } else {
            groups
                .entry(display_name(site).into())
                .or_default()
                .push(Entry::Site(index));
        }
    }
    let services = instances(s)
        .iter()
        .enumerate()
        .filter_map(|(i, instance)| matches_query(instance, &query).then_some(Entry::Service(i)))
        .collect::<Vec<_>>();
    let mut rows = Vec::new();
    let mut append = |name: &str, list: Vec<Entry>| {
        if !list.is_empty() {
            if !compact {
                rows.push(Entry::Heading(name.to_owned(), list.len()));
            }
            rows.extend(list);
        }
    };
    append(
        s.tr("Running sites", "켜진 사이트", "起動中のサイト"),
        running,
    );
    for (name, rows) in groups {
        append(&name, rows);
    }
    append(
        s.tr("Databases & services", "DB와 서비스", "DB とサービス"),
        services,
    );
    rows
}
pub fn row_offset(s: &State, id: &str) -> f32 {
    let selected = id
        .strip_prefix("service:")
        .map_or_else(|| format!("project-{id}"), |v| format!("backing-{v}"));
    entries(s, false)
        .iter()
        .take_while(|entry| entry.key(s) != selected)
        .map(|entry| entry.height(s))
        .sum()
}

fn short_status(s: &State, site: &Value) -> String {
    if site["running"] != true {
        return s.tr("Stopped", "꺼짐", "停止中").into();
    }
    if site["idle_effective"] == 0 || site["idle_override"] == 0 {
        return s.tr("Keep on", "계속 켜 둠", "常時起動").into();
    }
    if let Some(seconds) = site["seconds_left"].as_u64() {
        let minutes = seconds.div_ceil(60);
        return if minutes == 0 {
            s.tr("Stopping soon", "곧 꺼짐", "まもなく停止").into()
        } else {
            format!("{minutes}{}", s.tr("m left", "분 남음", "分残り"))
        };
    }
    s.tr("Running", "켜짐", "起動中").into()
}
fn symbol(v: &Value, service: bool) -> (&'static str, Color) {
    if service {
        return (
            if v["kind"] == "mailpit" {
                "mail"
            } else {
                "database"
            },
            Color::srgb(0x65d6cf),
        );
    }
    match string(v, "runtime") {
        "supabase" => ("database", Color::srgb(0x68e6b2)),
        "docker" | "compose" => ("box", Color::srgb(0x83bfff)),
        _ => match string(v, "framework").to_lowercase().as_str() {
            "laravel" | "lumen" => ("box", Color::srgb(0xff838a)),
            "next" | "next.js" | "vite" | "astro" | "nuxt" | "react" | "vue" => {
                ("web", Color::srgb(0xa8c5fe))
            }
            _ => ("terminal", Color::srgb(0xb1ddec)),
        },
    }
}
fn entry_view(s: &State, p: Palette, entry: &Entry, compact: bool) -> El {
    let (v, service) = match entry {
        Entry::Heading(name, n) => {
            return row()
                .h(entry.height(s))
                .center_y()
                .px(4.)
                .pt(4.)
                .gap(5.)
                .child(bold(name, 12., p.muted).grow(1.).min_w(0.))
                .child(label(n.to_string(), 11.5, p.muted));
        }
        Entry::Site(i) => (&sites(s)[*i], false),
        Entry::Service(i) => (&instances(s)[*i], true),
    };
    let id = string(v, "id");
    let node = if service {
        format!("service:{id}")
    } else {
        id.to_owned()
    };
    let selected = s.traffic.node() == Some(&node);
    let running = v["running"] == true || v["status"] == "running";
    let branch = string(v, "branch");
    let name = display_name(v);
    let basename = std::path::Path::new(string(v, "path"))
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or("");
    let title = if !service && !running && !branch.is_empty() && !compact {
        branch
    } else {
        name
    };
    let subtitle = if service {
        format!("{} · {}", string(v, "kind"), v["port"])
    } else if !running && !branch.is_empty() {
        format!("{} · {}", basename, string(v, "framework"))
    } else if !branch.is_empty() {
        branch.into()
    } else {
        string(v, "framework").into()
    };
    let (glyph, tone) = symbol(v, service);
    let logo = if service {
        crate::technology::logo(string(v, "kind"), 20., true, 1.)
    } else {
        crate::technology::project(v, 20., true, 1.)
    };
    let img = el()
        .size(22., 22.)
        .center()
        .child(logo.unwrap_or_else(|| icon(glyph, 20., tone)))
        .child(
            el().absolute(14., 14.)
                .size(9., 9.)
                .radius(5.)
                .fill(if running {
                    Color::srgb(0x47d699)
                } else {
                    Color::srgb(0x838ca3)
                })
                .border(1.4, p.card),
        );
    let tip = if service {
        format!("{name} · 127.0.0.1:{}", v["port"])
    } else {
        format!(
            "{} · {}\n{}\n{}\n{}",
            name,
            string(v, "framework"),
            branch,
            string(v, "domain"),
            string(v, "path")
        )
    };
    let mut body = if compact {
        col().center().gap(3.)
    } else {
        row().px(9.).center_y().gap(9.)
    };
    body = body
        .key(entry.key(s))
        .h(entry.height(s) - if s.layout.dense { 5. } else { 7. })
        .grow(1.)
        .min_w(0.)
        .role("button")
        .checked(selected)
        .focusable(true)
        .label(tip.clone())
        .help(tip)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.select_node(&node);
            s.finish_action(tx);
        })
        .child(img);
    if compact {
        let short = if service || branch.is_empty() {
            title
        } else {
            branch.rsplit('/').next().unwrap_or(title)
        };
        body = body.child(label(short, 10.5, p.ink).w(54.));
    } else {
        body = body.child(
            col()
                .w(0.)
                .grow(1.)
                .gap(3.)
                .child(bold(title, 13.5, p.ink))
                .child(label(subtitle, 11.5, p.muted)),
        );
    }
    let mut card = row()
        .w_full()
        .h(entry.height(s) - if s.layout.dense { 4. } else { 6. })
        .center_y()
        .fill(if selected { p.soft } else { p.card })
        .border(1., if selected { p.accent } else { p.line })
        .radius(8.)
        .hover(p.hover)
        .child(body);
    if !service && !compact {
        let key = id.to_owned();
        let pinned = v["idle_override"] == 0;
        if running
            && !pinned
            && let Some(ttl) = v["seconds_left"].as_u64()
        {
            card = card.child(label(
                format!("{}{}", ttl.div_ceil(60), s.tr("m", "분", "分")),
                11.,
                p.muted,
            ));
        }
        let tip = if pinned {
            s.tr(
                "Restore automatic stop",
                "자동 종료 다시 켜기",
                "自動停止を有効化",
            )
        } else {
            s.tr("Keep running", "계속 켜 두기", "常時起動")
        };
        card = card
            .child(tool(
                format!("keep-{id}"),
                if pinned { "timer-off" } else { "timer" },
                tip,
                Palette {
                    ink: if pinned {
                        Color::srgb(0x64eedc)
                    } else {
                        p.muted
                    },
                    ..p
                },
                move |s| {
                    s.request(
                        "idle",
                        json!({"id":key,"minutes":if pinned {None}else{Some(0)}}),
                    )
                },
            ))
            .child(el().w(3.));
    }
    col().w_full().h(entry.height(s)).center_y().child(card)
}

pub fn sidebar(s: &State, p: Palette, width: f32, compact: bool) -> El {
    let (top, bottom) = if s.layout.theme == 3 {
        (0x382157, 0x1b1234)
    } else if p.dark {
        (0x162139, 0x0f1525)
    } else {
        (0x24345b, 0x111d36)
    };
    let ink = Palette {
        bg: Color::srgb(bottom),
        sidebar: Color::srgb(top),
        card: Color::WHITE.alpha(0.055),
        field: Color::WHITE.alpha(0.10),
        soft: Color::srgb(0x385794),
        accent: Color::srgb(0x81b6ff),
        line: Color::WHITE.alpha(0.11),
        muted: Color::srgb(0xbac6e0),
        ink: Color::WHITE,
        hover: Color::WHITE.alpha(0.13),
        ..p
    };
    let mut side = col()
        .key("sidebar")
        .w(width)
        .h_full()
        .gradient(ink.sidebar, ink.bg)
        .px(if compact { 7. } else { 11. })
        .pb(8.);
    let mut title = row()
        .key("nav-traffic")
        .h(52.)
        .center_y()
        .gap(8.)
        .window_drag();
    if compact {
        title = title.center().child(brand(37.));
    } else {
        title = title
            .px(2.)
            .child(brand(40.))
            .child(
                col()
                    .gap(1.)
                    .child(bold("BranchQuay", 18., ink.ink))
                    .child(label(
                        format!("v{}", env!("CARGO_PKG_VERSION")),
                        11.,
                        ink.muted,
                    )),
            )
            .child(spacer())
            .child(tool(
                "sidebar-add",
                "plus",
                s.tr("Project folders", "폴더 추가", "フォルダを追加"),
                ink,
                folder,
            ));
    }
    side = side
        .child(el().key("window-controls").h(28.).window_drag())
        .child(title);
    if !compact {
        side = side.child(el().key("search-gap").h(4.)).child(
            field(
                "project-search",
                &s.projects.search,
                s.tr(
                    "Name, branch or domain",
                    "이름, 브랜치, 도메인 찾기",
                    "名前、ブランチ、ドメイン",
                ),
                ink,
                search,
            )
            .key("site-search"),
        );
        let roots = s.snapshot["roots"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        if roots.len() > 1 {
            let mut filter = row()
                .key("folder-scopes")
                .gap(3.)
                .h(35.)
                .center_y()
                .scroll_x()
                .child(choice(
                    "root-all",
                    s.tr("All", "전체", "すべて"),
                    s.projects.folder.is_empty(),
                    ink,
                    |s| s.projects.folder.clear(),
                ));
            for (i, root) in roots.iter().enumerate() {
                let path = string(root, "path").to_owned();
                let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
                filter = filter.child(choice(
                    format!("root-{i}"),
                    name,
                    s.projects.folder == path,
                    ink,
                    move |s| s.projects.folder = path.clone(),
                ));
            }
            side = side.child(filter);
        }
    }
    let list: Rc<[Entry]> = entries(s, compact).into();
    let mut scroll = col()
        .key("project-list")
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec::default());
    if list.is_empty() {
        if !compact {
            let empty = sites(s).is_empty();
            scroll = scroll
                .child(el().h(20.))
                .child(label(
                    if empty {
                        s.tr(
                            "No sites yet",
                            "등록된 사이트가 없습니다",
                            "サイトがありません",
                        )
                    } else {
                        s.tr("No matches", "검색 결과가 없습니다", "検索結果がありません")
                    },
                    12.5,
                    ink.muted,
                ))
                .child(el().h(12.))
                .child(button(
                    "clear-search",
                    if empty {
                        s.tr("Add folder", "폴더 추가", "フォルダを追加")
                    } else {
                        s.tr("Show all", "모두 보기", "すべて表示")
                    },
                    ink,
                    move |s| {
                        if empty {
                            folder(s)
                        } else {
                            s.projects.reset_search()
                        }
                    },
                ));
        }
    } else {
        let keys = list.clone();
        let heights = list.clone();
        let height = list.iter().map(|entry| entry.height(s)).sum::<f32>();
        scroll = scroll
            .retained_layer(RetainedLayerSpec::new(RetainedLayerId(1)).with_scroll(
                ScrollConfig::vertical(PopulatedRange::vertical(0., height), 0.),
            ))
            .child(
                col()
                    .w_full()
                    .key("project-rows")
                    .growth(rune::GrowthSpec::default())
                    .virtual_rows(
                        list.len(),
                        53.,
                        move |s: &State, i| format!("sidebar-{}-{}", i, keys[i].key(s)).into(),
                        move |s: &State, i| entry_view(s, ink, &list[i], compact),
                    )
                    .virtual_row_heights(move |s: &State, i| heights[i].height(s))
                    .virtual_overscan(1., 0.25)
                    .virtual_fill(rune::VirtualFill::Eager),
            );
    }
    let mut action = row()
        .key("nav-services")
        .label(s.tr("Manage services", "서비스 관리", "サービス管理"))
        .role("button")
        .h(37.)
        .radius(7.)
        .focusable(true)
        .gap(7.)
        .center_y()
        .hover(ink.hover)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.navigate(Page::Services);
            s.finish_action(tx)
        })
        .child(icon("database", 17., ink.muted));
    if compact {
        action = action.center();
    } else {
        action = action
            .px(8.)
            .child(bold(
                s.tr("Manage services", "서비스 관리", "サービス管理"),
                13.,
                ink.ink,
            ))
            .child(spacer())
            .child(icon("plus", 15., ink.muted));
    }
    side.child(scroll)
        .child(el().key("divider-services").h(1.).fill(ink.line))
        .child(el().key("gap-services").h(5.))
        .child(action)
}

fn action(s: &State, p: Palette, site: &Value, key: &str) -> El {
    let id = string(site, "id").to_owned();
    let trusted = site["trusted"] == true;
    let running = site["running"] == true;
    let title = if running {
        s.tr("Stop", "끄기", "停止")
    } else if trusted {
        s.tr("Start", "켜기", "起動")
    } else {
        s.tr("Review and start", "검토 후 켜기", "確認して起動")
    };
    tool(
        key.to_string(),
        if running { "stop" } else { "play" },
        title,
        Palette {
            ink: if running { p.red } else { p.accent },
            ..p
        },
        move |s| {
            if !running && !trusted {
                s.review = Some(id.clone());
                s.navigate(Page::Trust);
            } else {
                s.request(if running { "stop" } else { "start" }, json!({"id":id}));
            }
        },
    )
    .border(1., p.line)
}
fn log_action(s: &State, p: Palette, id: &str, title: &str, key: &str) -> El {
    let id = id.to_owned();
    let title = title.to_owned();
    tool(
        key.to_owned(),
        "log",
        s.tr("Logs", "로그", "ログ"),
        p,
        move |s| s.open_logs(&id, &title),
    )
    .border(1., p.line)
}
fn panel_title(s: &State, p: Palette, title: &str) -> El {
    row()
        .center_y()
        .gap(6.)
        .child(bold(title, 15., p.ink).min_w(0.).grow(1.))
        .child(
            tool(
                "close-project",
                "close",
                s.tr("Close", "닫기", "閉じる"),
                p,
                |s| {
                    s.traffic.set_node(None);
                    s.projects.dismiss();
                },
            )
            .border(1., p.line),
        )
}
fn copy_line(s: &State, p: Palette, caption: &str, address: &str, open: bool) -> El {
    let address = address.to_owned();
    let mut item = row().center_y().gap(5.).w_full().child(if open {
        let url = address.clone();
        label(caption, 12.5, p.accent)
            .key("open-project")
            .role("link")
            .label(address.clone())
            .focusable(true)
            .grow(1.)
            .min_w(0.)
            .help(address.clone())
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.open_url(&url);
                s.finish_action(tx);
            })
    } else {
        mono(caption, 12., p.ink)
            .grow(1.)
            .min_w(0.)
            .selectable(true)
    });
    item = item.child(tool(
        format!("copy-{caption}"),
        "copy",
        s.tr("Copy address", "주소 복사", "アドレスをコピー"),
        p,
        move |s| s.copy(&address),
    ));
    item
}
fn site_panel(s: &State, p: Palette, site: &Value) -> El {
    let name = display_name(site);
    let id = string(site, "id");
    let is_trusted = site["trusted"] == true;
    let mut actions = row()
        .gap(6.)
        .center_y()
        .child(action(s, p, site, "project-action"))
        .child(log_action(s, p, id, name, "open-log"));
    if is_trusted {
        let key = id.to_owned();
        actions = actions.child(button("open-env", ".env", p, move |s| {
            environment::open(s, &key)
        }));
    }
    let status = if is_trusted {
        short_status(s, site)
    } else {
        s.tr(
            "Review before first run",
            "첫 실행 전 검토",
            "初回実行時に確認",
        )
        .into()
    };
    actions = actions.child(label(status, 12., p.muted).grow(1.).min_w(0.));
    let sub = [string(site, "branch"), string(site, "framework")]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let mut info = col()
        .gap(7.)
        .child(panel_title(s, p, name))
        .child(label(sub, 12., p.muted))
        .child(actions);
    let current = site["idle_override"].as_u64();
    let base = s.snapshot["idle_minutes"]
        .as_u64()
        .or(site["idle"].as_u64())
        .unwrap_or(20);
    let format_minutes = |minutes: u64| {
        if minutes == 0 {
            s.tr("Keep running", "계속 켜 두기", "常時起動").into()
        } else {
            format!("{minutes}{}", s.tr(" min", "분", "分"))
        }
    };
    let default_label = format!(
        "{} ({})",
        s.tr("Default", "기본값", "既定"),
        format_minutes(base)
    );
    let idle_text = current
        .map(format_minutes)
        .unwrap_or_else(|| default_label.clone());
    let choices = [
        None,
        Some(5),
        Some(10),
        Some(20),
        Some(30),
        Some(40),
        Some(60),
        Some(120),
        Some(240),
        Some(480),
        Some(0),
    ]
    .into_iter()
    .map(|number| {
        let key = id.to_owned();
        let caption = number
            .map(format_minutes)
            .unwrap_or_else(|| default_label.clone());
        (
            format!(
                "idle-option-{}",
                number.map_or("default".into(), |v| v.to_string())
            ),
            caption,
            Box::new(move |s: &mut State| s.request("idle", json!({"id":key,"minutes":number})))
                as Box<dyn Fn(&mut State)>,
        )
    })
    .collect();
    info = info.child(
        row()
            .center_y()
            .gap(4.)
            .child(
                label(s.tr("Auto-stop", "자동 종료", "自動停止"), 12.5, p.ink)
                    .min_w(0.)
                    .grow(1.),
            )
            .child(settings::controls::select(
                s,
                p,
                "site-idle",
                &idle_text,
                choices,
            )),
    );
    if let Some(url) = site["url"].as_str().filter(|url| !url.is_empty()) {
        let mut domain = string(site, "domain");
        if domain.is_empty() {
            domain = url;
        }
        info = info
            .child(el().h(1.).fill(p.line))
            .child(copy_line(s, p, domain, url, true));
    }
    info = info.child(
        text(string(site, "path").to_owned())
            .font(TextStyle::new(12., 400.))
            .color(p.muted)
            .wrap_anywhere()
            .selectable(true),
    );
    let workers = sites(s)
        .iter()
        .filter(|item| item["worker_of"] == id)
        .collect::<Vec<_>>();
    if !workers.is_empty() {
        info = info.child(bold("Worker", 12.5, p.ink));
        for worker in workers {
            let key = string(worker, "id");
            let name = string(worker, "name");
            info = info.child(
                row()
                    .center_y()
                    .gap(6.)
                    .child(
                        el().size(7., 7.)
                            .radius(4.)
                            .fill(if worker["running"] == true {
                                p.green
                            } else {
                                p.line
                            }),
                    )
                    .child(label(name, 12., p.ink).grow(1.).min_w(0.))
                    .child(action(s, p, worker, &format!("worker-toggle-{key}")))
                    .child(log_action(s, p, key, name, &format!("worker-log-{key}"))),
            );
        }
    }
    if let Some(dependencies) = site["dependency_ids"]
        .as_array()
        .filter(|ids| !ids.is_empty())
    {
        info = info.child(bold(
            s.tr("Dependencies", "의존 서비스", "依存サービス"),
            12.5,
            p.ink,
        ));
        for id in dependencies.iter().filter_map(Value::as_str) {
            let Some(dependency) = lookup(s, id) else {
                continue;
            };
            let target = id.to_owned();
            let title = display_name(dependency);
            let status = if dependency["trusted"] == true {
                short_status(s, dependency)
            } else {
                s.tr("Review", "검토 필요", "要確認").into()
            };
            info = info.child(
                row()
                    .key(format!("dependency-{id}"))
                    .role("button")
                    .focusable(true)
                    .label(title.to_owned())
                    .center_y()
                    .h(26.)
                    .gap(5.)
                    .radius(5.)
                    .hover(p.hover)
                    .child(label(title, 12., p.accent).grow(1.).min_w(0.))
                    .child(label(status, 11., p.muted))
                    .child(icon("chevron", 13., p.muted))
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.reveal(&target);
                        s.finish_action(tx);
                    }),
            );
        }
    }
    if is_trusted {
        let key = id.to_owned();
        info = info.child(el().h(1.).fill(p.line)).child(danger(
            "revoke-trust",
            s.tr("Revoke trust", "신뢰 취소", "信頼を解除"),
            p,
            move |s| s.request("revoke", json!({"id":key})),
        ));
    }
    info
}
fn service_panel(s: &State, p: Palette, v: &Value) -> El {
    let key = string(v, "id").to_owned();
    let name = string(v, "name");
    let running = v["status"] == "running";
    let id = key.clone();
    let mut header = row().center_y().gap(6.);
    if !s.busy && matches!(string(v, "status"), "running" | "stopped" | "missing") {
        header = header.child(
            tool(
                "backing-toggle",
                if running { "stop" } else { "play" },
                if running {
                    s.tr("Stop", "끄기", "停止")
                } else {
                    s.tr("Start", "켜기", "起動")
                },
                p,
                move |s| {
                    s.request(
                        if running {
                            "services/stop"
                        } else {
                            "services/start"
                        },
                        json!({"id":id}),
                    )
                },
            )
            .border(1., p.line),
        );
    }
    header = header
        .child(log_action(
            s,
            p,
            &format!("service:{key}"),
            name,
            "open-log",
        ))
        .child(label(services_status(s, v), 12., p.muted));
    let address = format!("127.0.0.1:{}", v["port"]);
    let mut info = col()
        .gap(7.)
        .child(panel_title(s, p, name))
        .child(label(
            format!("{} · {}", string(v, "kind"), string(v, "version")),
            12.,
            p.muted,
        ))
        .child(header)
        .child(copy_line(s, p, &address, &address, false));
    if let Some(port) = v["web_port"].as_u64().filter(|n| *n > 0) {
        let url = format!("http://127.0.0.1:{port}/");
        info = info.child(copy_line(s, p, &url, &url, true));
    }
    info.child(button(
        "manage-service",
        s.tr(
            "Connection and credentials",
            "연결 및 인증 정보",
            "接続と認証情報",
        ),
        p,
        move |s| {
            s.services.select(&key);
            s.navigate(Page::Services);
        },
    ))
}
fn services_status(s: &State, v: &Value) -> String {
    crate::services::status_text(s, string(v, "status"))
}
pub fn inspector(s: &State, p: Palette, w: f32) -> El {
    let node = s.traffic.node().unwrap_or_default();
    let container = s.snapshot["containers"]
        .as_array()
        .and_then(|items| items.iter().find(|c| c["id"] == node));
    let owner = container.map_or(node, |c| string(c, "project"));
    let current = instances(s).iter().find(|v| {
        node.strip_prefix("service:") == v["id"].as_str()
            || (container.is_some() && v["name"] == owner)
    });
    let panel = if let Some(site) = lookup(s, owner) {
        site_panel(s, p, site)
    } else if let Some(instance) = current {
        service_panel(s, p, instance)
    } else {
        let title = match node {
            "Browser" => s.tr("Browser", "브라우저", "ブラウザ"),
            "Client" => s.tr("Local client", "로컬 프로그램", "ローカルクライアント"),
            _ => container.map_or(node, |c| string(c, "name")),
        };
        let mut pane = col().gap(9.).child(panel_title(s, p, title));
        if let Some(e) = s.snapshot["events"]
            .as_array()
            .and_then(|list| list.iter().find(|e| e["to"] == node && e["kind"] == "tcp"))
        {
            let address = format!("{}:{}", string(e, "target_ip"), e["port"]);
            pane = pane
                .child(label(string(e, "protocol"), 13., p.muted))
                .child(copy_line(s, p, &address, &address, false));
        }
        pane
    };
    panel
        .key("project-inspector")
        .w_full()
        .padding(12.)
        .scroll(ScrollSpec::default())
        .w(w)
        .h_full()
        .fill(p.card)
}

pub fn review(s: &State, p: Palette) -> El {
    let mut content = col().padding(20.).gap(12.).fill(p.card);
    if let Some(site) = s.review.as_deref().and_then(|id| lookup(s, id)) {
        let id = string(site, "id").to_owned();
        let command = joined(site, "command", " ");
        let mut details = col()
            .min_h(0.)
            .grow(1.)
            .gap(7.)
            .scroll(ScrollSpec::default())
            .child(bold(display_name(site), 16., p.ink))
            .child(
                label(string(site, "path"), 12., p.muted)
                    .wrap_anywhere()
                    .selectable(true),
            )
            .child(
                mono(
                    if command.is_empty() {
                        string(site, "runtime").into()
                    } else {
                        command
                    },
                    12.,
                    p.ink,
                )
                .wrap_anywhere()
                .selectable(true),
            );
        let dependencies = joined(site, "depends_on", ", ");
        if !dependencies.is_empty() {
            details = details.child(
                label(
                    format!(
                        "{}  {dependencies}",
                        s.tr("Dependencies", "의존 서비스", "依存サービス")
                    ),
                    12.,
                    p.muted,
                )
                .wrap(),
            );
        }
        let only_id = id.clone();
        let guidance = if site["worker_of"].is_string() {
            s.tr(
                "This worker runs as you and may consume queued jobs or run scheduled tasks. Check its database and queue targets first.",
                "Worker는 내 계정으로 큐의 작업을 가져가거나 예약 작업을 실행할 수 있습니다. 연결할 DB와 큐를 먼저 확인하세요.",
                "Worker は自分の権限でキューの処理や定期実行を行えます。接続するデータベースとキューを確認してください。",
            )
        } else {
            s.tr(
                "Trust lets this project run code as you. Review its commands and dependencies first.",
                "신뢰한 사이트의 코드는 내 계정으로 실행됩니다. 명령과 의존 서비스를 먼저 확인하세요.",
                "信頼したサイトは自分の権限で実行できます。コマンドと依存サービスを確認してください。",
            )
        };
        let controls = row()
            .gap(8.)
            .child(spacer())
            .child(button(
                "cancel-trust",
                s.tr("Cancel", "취소", "キャンセル"),
                p,
                |s| s.navigate(Page::Traffic),
            ))
            .child(button(
                "trust-only",
                s.tr("Trust only", "신뢰만 하기", "信頼のみ"),
                p,
                move |s| s.request("trust-only", json!({"id":only_id})),
            ))
            .child(primary(
                "confirm-trust",
                s.tr("Trust and start", "신뢰하고 시작", "信頼して起動"),
                p,
                move |s| s.request("trust", json!({"id":id})),
            ));
        content = content
            .child(bold(
                s.tr("Review before starting", "실행 전 확인", "起動前の確認"),
                19.,
                p.ink,
            ))
            .child(details)
            .child(label(guidance, 13., p.muted).wrap())
            .child(controls);
    }
    content
}

pub fn logs(s: &State, p: Palette) -> El {
    let data = s.projects.log.as_ref();
    let title = data.map_or("", |v| v.title.as_str());
    let lines = data
        .map(|v| v.text.as_str())
        .filter(|t| !t.is_empty())
        .unwrap_or(s.tr("No logs yet", "로그가 없습니다.", "ログはありません。"));
    col()
        .fill(p.card)
        .padding(16.)
        .gap(12.)
        .child(
            row()
                .center_y()
                .gap(8.)
                .child(
                    bold(
                        format!("{title}  {}", s.tr("Logs", "로그", "ログ")),
                        16.,
                        p.ink,
                    )
                    .min_w(0.)
                    .grow(1.),
                )
                .child(button(
                    "refresh-log",
                    s.tr("Refresh", "새로 읽기", "再読み込み"),
                    p,
                    |s| s.refresh(),
                ))
                .child(tool(
                    "close-log",
                    "close",
                    s.tr("Close", "닫기", "閉じる"),
                    p,
                    |s| s.navigate(Page::Traffic),
                )),
        )
        .child(
            col()
                .key("log-scroll")
                .grow(1.)
                .w_full()
                .min_h(0.)
                .fill(p.bg)
                .padding(13.)
                .radius(8.)
                .scroll(ScrollSpec { stick_bottom: true })
                .child(
                    text(lines.to_owned())
                        .key("log-text")
                        .font(code_style(s.layout.font_size as f32))
                        .color(p.ink)
                        .selectable(true)
                        .wrap_anywhere()
                        .w_full(),
                ),
        )
}
pub(crate) fn settings(s: &State, p: Palette, width: f32) -> El {
    let mut folders = group(p);
    for root in s.snapshot["roots"].as_array().into_iter().flatten() {
        let folder = string(root, "path").to_owned();
        let depth = root["depth"].as_u64().unwrap_or(2);
        let mut line = row()
            .w_full()
            .gap(11.)
            .center_y()
            .child(icon("folder", 21., p.accent))
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .gap(3.)
                    .child(label(&folder, 13., p.ink).selectable(true))
                    .child(label(
                        format!("{}  {depth}", s.tr("Depth", "깊이", "深さ")),
                        11.5,
                        p.muted,
                    )),
            );
        if s.projects.removing.as_ref() == Some(&folder) {
            line = line
                .child(button(
                    "cancel-folder",
                    s.tr("Cancel", "취소", "キャンセル"),
                    p,
                    |s| s.projects.removing = None,
                ))
                .child(danger(
                    "confirm-folder",
                    s.tr("Unregister", "등록 해제", "登録解除"),
                    p,
                    move |s| {
                        s.projects.removing = None;
                        s.request("remove", json!({"path":folder}));
                    },
                ));
            folders = folders.child(line).child(label(
                s.tr(
                    "Projects here will stop. Files are kept.",
                    "이 폴더의 프로젝트는 중지되고 파일은 유지됩니다.",
                    "ここにあるプロジェクトは停止します。ファイルは残ります。",
                ),
                12.,
                p.orange,
            ));
        } else {
            let edit = folder.clone();
            line = line
                .child(button(
                    format!("edit-{folder}"),
                    s.tr("Edit", "편집", "編集"),
                    p,
                    move |s| {
                        s.projects.picked(edit.clone());
                        s.projects.depth = depth.min(8) as usize;
                    },
                ))
                .child(button(
                    format!("remove-{folder}"),
                    s.tr("Unregister", "등록 해제", "登録解除"),
                    p,
                    move |s| s.projects.removing = Some(folder.clone()),
                ));
            folders = folders.child(line);
        }
        folders = folders.child(el().h(1.).fill(p.line));
    }
    let mut levels = row().gap(2.).padding(3.).radius(8.).fill(p.sidebar);
    for depth in 0..=8 {
        levels = levels.child(
            choice(
                format!("depth-{depth}"),
                depth.to_string(),
                s.projects.depth == depth,
                p,
                move |s| s.projects.depth = depth,
            )
            .w(27.),
        );
    }
    let update = s.snapshot["roots"]
        .as_array()
        .is_some_and(|v| v.iter().any(|root| root["path"] == s.projects.path.text));
    folders = folders
        .child(
            row()
                .center_y()
                .gap(8.)
                .child(
                    field(
                        "root-path",
                        &s.projects.path,
                        s.tr("Folder path", "폴더 경로", "フォルダのパス"),
                        p,
                        path,
                    )
                    .w(0.)
                    .grow(1.),
                )
                .child(button(
                    "browse",
                    s.tr("Choose…", "선택…", "選択…"),
                    p,
                    |s| s.pick_folder(),
                )),
        )
        .child(
            row()
                .center_y()
                .gap(12.)
                .child(label(
                    s.tr("Scan depth", "검색 깊이", "検索の深さ"),
                    13.,
                    p.ink,
                ))
                .child(levels)
                .child(rune::spacer())
                .child(primary(
                    "add-root",
                    if update {
                        s.tr("Save", "저장", "保存")
                    } else {
                        s.tr("Add folder", "폴더 추가", "フォルダを追加")
                    },
                    p,
                    |s| {
                        let path = s.projects.path.text.trim().to_owned();
                        if path.is_empty() {
                            s.pick_folder();
                            return;
                        }
                        s.request("add", json!({"path":path,"depth":s.projects.depth}));
                    },
                )),
        );
    let help = s.tr(
        "Depth 0 scans just this folder. Each step adds one level of subfolders.",
        "깊이 0은 선택한 폴더만 검색합니다. 깊이를 1씩 높이면 하위 폴더를 한 단계 더 검색합니다.",
        "深さ 0 は選択したフォルダのみを検索します。1 増やすごとに検索する階層が 1 つ増えます。",
    );
    col()
        .w(width.min(680.))
        .gap(10.)
        .pt(8.)
        .child(bold(
            s.tr("Project folders", "프로젝트 폴더", "プロジェクトフォルダ"),
            16.,
            p.ink,
        ))
        .child(folders)
        .child(label(help, 12., p.muted).wrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_respect_folder_boundaries_branch_domain_and_search() {
        let p = json!({"name":"App","path":"/work/app","branch":"topic/fix","domain":"app.localhost","framework":"Rust","running":true});
        assert!(inside(&p, "/work") && !inside(&p, "/wor"));
        assert!(matches_query(&p, "rust topic"));
        assert!(matches_query(&p, "app.localhost"));
        assert!(!matches_query(&p, "other"));
    }
    #[test]
    fn worktrees_are_included_only_in_their_own_and_linked_folders() {
        let p = json!({"name":"feature-a", "branch":"review/feature-a", "path":"/trees/a", "worktree_group":"Studio", "linked_roots":["/work"]});
        assert!(inside(&p, "/work") && inside(&p, "/trees"));
        assert!(!inside(&p, "/wo") && !inside(&p, "/work/other"));
        assert!(matches_query(&p, "studio review"));
    }

    #[test]
    fn selection_logs_are_isolated() {
        let mut p = Projects::default();
        p.begin_log("a", "App");
        assert!(!p.logs("b", json!({"logs":"wrong"})));
        assert!(p.logs("a", json!({"logs":"right"})));
        p.end_log();
        assert!(!p.logs("a", json!({"logs":"late"})));
        assert_eq!(p.log_id(), None);
    }
}
