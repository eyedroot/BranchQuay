mod routes;
use crate::{Page, State, design::*, environment, settings};
use rune::present::{PopulatedRange, RetainedLayerId, RetainedLayerSpec, ScrollConfig};
use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, spacer, text};
use serde_json::{Value, json};
use std::{collections::BTreeMap, rc::Rc};

#[derive(Default)]
struct Log {
    id: String,
    title: String,
    text: String,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Running,
    Favorites,
}

pub(crate) struct Projects {
    search: TextEdit,
    filter: Filter,
    path: TextEdit,
    manual_folder: bool,
    depth: usize,
    removing: Option<String>,
    log: Option<Log>,
    connections_open: bool,
    route_pending: Option<routes::Change>,
}

impl Default for Projects {
    fn default() -> Self {
        Self {
            search: TextEdit::default(),
            filter: Filter::All,
            path: TextEdit::default(),
            manual_folder: false,
            depth: 2,
            removing: None,
            log: None,
            connections_open: false,
            route_pending: None,
        }
    }
}
impl Projects {
    #[cfg(test)]
    pub fn find(&mut self, query: &str) {
        self.search = TextEdit::new(query);
    }
    pub fn finish_edit(&mut self) {
        self.path = TextEdit::default();
        self.depth = 2;
        self.manual_folder = false;
    }
    pub fn reset_search(&mut self) {
        self.search = TextEdit::default();
        self.filter = Filter::All;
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
        self.route_pending = None;
    }
    pub fn escape(&mut self) -> bool {
        self.route_pending.take().is_some() || self.removing.take().is_some()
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
    Heading(String, String, usize, bool),
    Site(usize, bool),
    Service(usize),
}
impl Entry {
    fn height(&self, s: &State) -> f32 {
        if s.layout.collapsed {
            return if s.layout.dense { 36. } else { 40. };
        }
        let extra = s.layout.font_size.saturating_sub(13) as f32;
        match self {
            Self::Heading(..) if s.layout.dense => 25. + extra,
            Self::Heading(..) => 31.,
            _ if s.layout.dense => 34. + extra * 2.,
            _ => 39. + extra,
        }
    }
    fn key(&self, s: &State) -> String {
        match self {
            Entry::Heading(key, _, _, _) => format!("group-{key}"),
            Entry::Site(index, _) => format!("project-{}", string(&sites(s)[*index], "id")),
            Entry::Service(index) => format!("backing-{}", string(&instances(s)[*index], "id")),
        }
    }
}
fn entries(s: &State, compact: bool) -> Vec<Entry> {
    let query = s.projects.search.text.to_lowercase();
    let show_all_matches = !query.is_empty() || s.projects.filter != Filter::All;
    let mut checkout_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for site in sites(s) {
        let checkout = string(site, "checkout_path");
        if !checkout.is_empty() && !site["worker_of"].is_string() {
            *checkout_counts.entry(checkout).or_default() += 1;
        }
    }
    let mut groups: BTreeMap<&str, BTreeMap<&str, Vec<usize>>> = BTreeMap::new();
    let mut ungrouped = Vec::new();
    for (index, site) in sites(s).iter().enumerate() {
        if site["worker_of"].is_string()
            || !matches_query(site, &query)
            || (s.projects.filter == Filter::Running
                && site["running"] != true
                && site["starting"] != true
                && site["stopping"] != true)
            || (s.projects.filter == Filter::Favorites
                && !s.layout.favorites.contains(string(site, "id")))
        {
            continue;
        }
        let repository = string(site, "repository_path");
        let checkout = string(site, "checkout_path");
        if repository.is_empty() || checkout.is_empty() {
            ungrouped.push(index);
        } else {
            groups
                .entry(repository)
                .or_default()
                .entry(checkout)
                .or_default()
                .push(index);
        }
    }
    let mut rows = Vec::new();
    for (repository, checkouts) in groups {
        let repo_key = format!("repo:{repository}");
        let count = checkouts.values().map(Vec::len).sum();
        let repo_folded = s.layout.folded_projects.contains(&repo_key) && !show_all_matches;
        let title = std::path::Path::new(repository)
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or(repository)
            .to_owned();
        if !compact {
            rows.push(Entry::Heading(repo_key, title, count, repo_folded));
        }
        if repo_folded && !compact {
            continue;
        }
        for (checkout, projects) in checkouts {
            let single = checkout_counts.get(checkout) == Some(&1);
            if !single && !compact {
                let key = format!("checkout:{checkout}");
                let folded = s.layout.folded_projects.contains(&key) && !show_all_matches;
                let branch = string(&sites(s)[projects[0]], "branch");
                let title = if branch.is_empty() {
                    std::path::Path::new(checkout)
                        .file_name()
                        .and_then(|v| v.to_str())
                        .unwrap_or(checkout)
                } else {
                    branch
                };
                rows.push(Entry::Heading(
                    key,
                    title.to_owned(),
                    projects.len(),
                    folded,
                ));
                if folded {
                    continue;
                }
            }
            rows.extend(projects.into_iter().map(|index| Entry::Site(index, single)));
        }
    }
    rows.extend(ungrouped.into_iter().map(|index| Entry::Site(index, false)));
    let services: Vec<_> = instances(s)
        .iter()
        .enumerate()
        .filter_map(|(i, instance)| {
            (matches_query(instance, &query)
                && (s.projects.filter == Filter::All
                    || (s.projects.filter == Filter::Running && instance["status"] == "running")))
                .then_some(Entry::Service(i))
        })
        .collect();
    if !services.is_empty() && !compact {
        rows.push(Entry::Heading(
            "services".into(),
            s.tr("Databases & services", "DB와 서비스", "DB とサービス")
                .into(),
            services.len(),
            false,
        ));
    }
    rows.extend(services);
    rows
}

pub fn prune_folds(s: &mut State) {
    let Some(sites) = s.snapshot["projects"].as_array() else {
        return;
    };
    s.layout.folded_projects.retain(|key| {
        let Some((kind, path)) = key.split_once(':') else {
            return false;
        };
        let field = if kind == "repo" {
            "repository_path"
        } else {
            "checkout_path"
        };
        sites.iter().any(|site| string(site, field) == path)
    });
}

pub fn reveal(s: &mut State, id: &str) {
    s.projects.reset_search();
    if let Some(site) = lookup(s, id) {
        let repository = format!("repo:{}", string(site, "repository_path"));
        let checkout = format!("checkout:{}", string(site, "checkout_path"));
        s.layout.folded_projects.remove(&repository);
        s.layout.folded_projects.remove(&checkout);
    }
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

pub(crate) fn site_authority(site: &Value) -> &str {
    let url = string(site, "url");
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or_else(|| string(site, "domain"))
}

pub(crate) fn startup_status(s: &State, p: Palette, site: &Value) -> Option<(&'static str, Color)> {
    if site["stopping"] == true {
        Some((s.tr("Stopping", "종료 중", "停止処理中"), p.orange))
    } else if site["starting"] == true {
        Some((s.tr("Starting", "시작 중", "起動中"), p.orange))
    } else if site["running"] != true && !string(site, "startup_error").is_empty() {
        Some((s.tr("Failed", "시작 실패", "起動失敗"), p.red))
    } else {
        None
    }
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
        "docker" | "docker-php" | "docker-php-mix" | "compose" => ("box", Color::srgb(0x83bfff)),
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
    let (v, service, single) = match entry {
        Entry::Heading(key, name, n, folded) => {
            let key = key.clone();
            let toggle = key != "services";
            return col().w_full().child(
                control_row()
                    .key(format!("group-{key}"))
                    .h(entry.height(s))
                    .px(4.)
                    .pl(if key.starts_with("checkout:") {
                        16.
                    } else {
                        4.
                    })
                    .pt(4.)
                    .gap(5.)
                    .role("button")
                    .focusable(toggle)
                    .label(name.clone())
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if toggle {
                            if !s.layout.folded_projects.remove(&key) {
                                s.layout.folded_projects.insert(key.clone());
                            }
                            s.save_layout();
                            s.finish_action(tx);
                        }
                    })
                    .child(label(
                        if !toggle {
                            ""
                        } else if *folded {
                            "▸"
                        } else {
                            "▾"
                        },
                        12.,
                        p.muted,
                    ))
                    .child(bold(name, 12., p.muted).grow(1.).min_w(0.))
                    .child(label(n.to_string(), 11.5, p.muted)),
            );
        }
        Entry::Site(i, single) => (&sites(s)[*i], false, *single),
        Entry::Service(i) => (&instances(s)[*i], true, false),
    };
    let id = string(v, "id");
    let node = if service {
        format!("service:{id}")
    } else {
        id.to_owned()
    };
    let selected = s.traffic.node() == Some(&node);
    let running = v["running"] == true || v["status"] == "running";
    let phase = startup_status(s, p, v);
    let branch = string(v, "branch");
    let name = string(v, "name");
    let (glyph, tone) = symbol(v, service);
    let logo = if service {
        crate::technology::logo(string(v, "kind"), 20., p.dark, 1.)
    } else {
        crate::technology::project(v, 20., p.dark, 1.)
    };
    let img = el()
        .size(22., 22.)
        .center()
        .child(logo.unwrap_or_else(|| icon(glyph, 20., tone)))
        .child(
            el().absolute(14., 14.)
                .size(9., 9.)
                .radius(5.)
                .fill(phase.map_or_else(
                    || {
                        if running {
                            p.green
                        } else {
                            Color::srgb(0x838ca3)
                        }
                    },
                    |(_, color)| color,
                ))
                .border(1.4, p.card),
        );
    let tip = if service {
        format!("{name} · 127.0.0.1:{}", v["port"])
    } else if compact {
        let domain = string(v, "domain");
        let status = phase.map_or_else(|| short_status(s, v), |(text, _)| text.into());
        [name, branch, domain, &status]
            .into_iter()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        let mut tip = format!(
            "{} · {}\n{}\n{}\n{}",
            name,
            string(v, "framework"),
            branch,
            string(v, "domain"),
            string(v, "path")
        );
        if let Some((status, _)) = phase {
            tip.push('\n');
            tip.push_str(status);
        }
        tip
    };
    let height = entry.height(s);
    let card_height = height - if compact || s.layout.dense { 4. } else { 6. };
    let mut body = if compact {
        control_row().center().h(card_height)
    } else {
        control_row()
            .h(card_height - 1.)
            .pl(if !service && !string(v, "repository_path").is_empty() {
                if single { 14. } else { 25. }
            } else {
                8.
            })
            .gap(9.)
    };
    body = body
        .key(entry.key(s))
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
    if !compact {
        let title = if !service && !branch.is_empty() && single {
            branch
        } else {
            name
        };
        body = body.child(col().w(0.).grow(1.).gap(3.).child(bold(title, 13.5, p.ink)));
        if let Some((status, color)) = phase {
            body = body.child(bold(status, 11., color).key(format!("project-status-{id}")));
        }
    }
    let mut card = control_row()
        .h(card_height)
        .fill(if selected { p.soft } else { Color::TRANSPARENT })
        .border(
            1.,
            if selected {
                p.accent
            } else {
                Color::TRANSPARENT
            },
        )
        .radius(8.)
        .hover(if compact && selected { p.soft } else { p.hover })
        .child(body);
    if compact {
        return col().w_full().h(height).center().child(card.w(card_height));
    }
    card = card.w_full();
    let favorite = s.layout.favorites.contains(id);
    if !service && (selected || favorite) {
        let key = id.to_owned();
        let title = if favorite {
            s.tr(
                "Remove from favorites",
                "즐겨찾기 해제",
                "お気に入りから削除",
            )
        } else {
            s.tr("Add to favorites", "즐겨찾기 추가", "お気に入りに追加")
        };
        card = card.child(
            tool(
                format!("favorite-{id}"),
                "star",
                title,
                Palette {
                    ink: if favorite { p.orange } else { p.muted },
                    ..p
                },
                move |s| {
                    if !s.layout.favorites.remove(&key) {
                        s.layout.favorites.insert(key.clone());
                    }
                    s.save_layout();
                },
            )
            .checked(favorite)
            .size(23., 26.),
        );
    }
    if !service && (selected || running || v["idle_override"] == 0) {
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
                    ink: if pinned { p.accent } else { p.muted },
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
    col().w_full().h(height).center_y().child(card)
}

pub fn sidebar(s: &State, p: Palette, width: f32, compact: bool) -> El {
    let ink = Palette {
        hover: p.ink.alpha(0.06),
        ..p
    };
    let mut side = col()
        .key("sidebar")
        .w(width)
        .h_full()
        .fill(ink.sidebar)
        .px(if compact { 7. } else { 11. })
        .pb(8.);
    let mut title = control_row()
        .key("nav-traffic")
        .h(52.)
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
                s.tr("Add folder", "폴더 추가", "フォルダを追加"),
                ink,
                State::pick_folder,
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
        let mut filters = control_row()
            .key("project-filters")
            .h(38.)
            .gap(2.)
            .scroll_x();
        for (key, title, filter) in [
            ("filter-all", s.tr("All", "전체", "すべて"), Filter::All),
            (
                "filter-running",
                s.tr("Running", "실행 중", "起動中"),
                Filter::Running,
            ),
            (
                "filter-favorites",
                s.tr("Favorites", "즐겨찾기", "お気に入り"),
                Filter::Favorites,
            ),
        ] {
            filters = filters.child(choice(
                key,
                title,
                s.projects.filter == filter,
                ink,
                move |s| s.projects.filter = filter,
            ));
        }
        side = side.child(filters);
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
                            s.pick_folder()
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
    let services = s.tr("Manage services", "서비스 관리", "サービス管理");
    let mut action = control_row()
        .key("nav-services")
        .label(services)
        .role("button")
        .h(37.)
        .radius(7.)
        .focusable(true)
        .gap(7.)
        .hover(ink.hover)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.navigate(Page::Services);
            s.finish_action(tx)
        })
        .child(icon("database", 17., ink.muted));
    if compact {
        action = col()
            .w_full()
            .h(37.)
            .center()
            .child(action.w(37.).center().help(services));
    } else {
        action = action
            .px(8.)
            .child(bold(services, 13., ink.ink))
            .child(spacer())
            .child(icon("plus", 15., ink.muted));
    }
    side.child(scroll)
        .child(el().key("divider-services").h(1.).fill(ink.line))
        .child(el().key("gap-services").h(5.))
        .child(action)
}

fn action(s: &State, p: Palette, site: &Value, key: &str) -> El {
    if site["starting"] == true || site["stopping"] == true {
        return icon("timer", 16., p.muted);
    }
    let id = string(site, "id").to_owned();
    let trusted = site["trusted"] == true;
    if trusted && let Some(receiver) = site["route_target_id"].as_str() {
        if site["route_unavailable"] == true {
            return icon("branch", 16., p.orange);
        }
        let receiver = receiver.to_owned();
        return tool(
            key.to_owned(),
            "branch",
            s.tr(
                "Show receiving worktree",
                "수신 워크트리 보기",
                "受信ワークツリーを表示",
            ),
            p,
            move |s| s.select_node(&receiver),
        )
        .border(1., p.line);
    }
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
    control_row()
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
    let mut item = control_row().gap(5.).w_full().child(if open {
        let url = address.clone();
        label(caption, 12.5, p.accent)
            .key("open-project")
            .wrap_anywhere()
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
            .wrap_anywhere()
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
fn runtime_title<'a>(s: &State, value: &'a str) -> &'a str {
    match value {
        "docker-php-mix" => "Docker · Laravel + Mix",
        "docker-php" => "Docker · Laravel",
        "docker" => "Dockerfile",
        "compose" => "Docker Compose",
        "process" => s.tr("Local process", "로컬 프로세스", "ローカルプロセス"),
        "external" => s.tr("External", "외부 서비스", "外部サービス"),
        "supabase" => "Supabase",
        other => other,
    }
}

fn runtime_details(s: &State, p: Palette, site: &Value, mut panel: El) -> El {
    let runtime = runtime_title(s, string(site, "runtime"));
    let engine = string(site, "engine_name");
    let image = string(site, "runtime_image");
    let summary = [runtime, engine]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join("  ·  ");
    if !summary.is_empty() {
        panel = panel.child(label(summary, 12., p.muted).key("runtime-summary").wrap());
    }
    if !image.is_empty() {
        panel = panel.child(
            mono(image, 12., p.muted)
                .key("runtime-image")
                .wrap_anywhere(),
        );
    }
    if let Some(version) = site["node_version"].as_str() {
        panel = panel.child(mono(format!("Node.js {version}"), 12., p.muted).key("runtime-node"));
    }
    if let Some(script) = site["asset_build"].as_str() {
        panel = panel.child(
            mono(format!("node:22-alpine  ·  {script}"), 12., p.muted)
                .key("runtime-assets")
                .wrap_anywhere(),
        );
    }
    panel
}

fn binding_name(s: &State, docker: bool, target: &str) -> String {
    match target {
        "" => s
            .tr("Project environment", ".env 기본값", ".env の既定値")
            .into(),
        "host" => if docker {
            "host.docker.internal"
        } else {
            "127.0.0.1"
        }
        .into(),
        _ => instances(s)
            .iter()
            .find(|service| target.strip_prefix("service:") == service["id"].as_str())
            .map(service_name)
            .unwrap_or_else(|| {
                s.tr("Service unavailable", "서비스 확인 필요", "サービスを確認")
                    .to_owned()
            }),
    }
}

fn service_name(service: &Value) -> String {
    format!("{} · {}", string(service, "name"), service["port"])
}

fn connection_panel(s: &State, p: Palette, site: &Value) -> El {
    let id = string(site, "id");
    let docker = string(site, "runtime").starts_with("docker");
    let editable = site["running"] != true && site["starting"] != true && site["stopping"] != true;
    let enabled = site["local_https"] == true;
    let count = site["connections"].as_object().map_or(0, |v| v.len()) + usize::from(enabled);
    let mut title = s
        .tr("Service connections", "서비스 연결", "サービス接続")
        .to_owned();
    if count > 0 {
        title.push_str(&format!(" · {count}"));
    }
    let mut panel = col().gap(7.).child(
        control_row()
            .key("connections-fold")
            .role("button")
            .focusable(true)
            .label(title.clone())
            .h(30.)
            .px(6.)
            .radius(6.)
            .hover(p.hover)
            .child(bold(title, 12.5, p.ink).grow(1.))
            .child(label(
                if s.projects.connections_open {
                    "▾"
                } else {
                    "▸"
                },
                13.,
                p.muted,
            ))
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.projects.connections_open = !s.projects.connections_open;
                s.finish_action(tx);
            }),
    );
    if !s.projects.connections_open {
        return panel;
    }
    let mut body = col()
        .gap(6.)
        .padding(9.)
        .fill(p.field)
        .border(1., p.line)
        .radius(8.);
    if docker {
        let title = s.tr("Container HTTPS", "컨테이너 HTTPS", "コンテナ HTTPS");
        if editable {
            let project_id = id.to_owned();
            body = body.child(settings::switch(
                "local-https",
                title,
                enabled,
                p,
                move |s| s.request("local-https", json!({"id":project_id,"enabled":!enabled})),
            ));
        } else {
            body = body.child(settings::setting(
                p,
                title,
                label(
                    if enabled {
                        s.tr("On", "켬", "オン")
                    } else {
                        s.tr("Off", "끔", "オフ")
                    },
                    12.,
                    if enabled { p.green } else { p.muted },
                ),
            ));
        }
        body = body
            .child(
                label(
                    s.tr(
                        "Use the local CA and relay *.localhost requests through BranchQuay.",
                        "컨테이너에서 로컬 인증서를 사용해 *.localhost 주소로 요청합니다.",
                        "ローカル CA を使用して *.localhost に接続します。",
                    ),
                    12.,
                    p.muted,
                )
                .wrap(),
            )
            .child(el().h(1.).fill(p.line));
    }
    for &(key, kinds) in branchquay::CONNECTION_TARGETS {
        let selected = binding_name(s, docker, string(&site["connections"], key));
        let mut row = col().gap(3.).child(mono(key, 11.5, p.muted));
        if editable {
            let mut targets = vec![
                ("original".to_owned(), binding_name(s, docker, ""), None),
                (
                    "host".to_owned(),
                    binding_name(s, docker, "host"),
                    Some("host".to_owned()),
                ),
            ];
            for service in instances(s)
                .iter()
                .filter(|v| kinds.contains(&string(v, "kind")))
            {
                let target = format!("service:{}", string(service, "id"));
                targets.push((target.clone(), service_name(service), Some(target)));
            }
            let choices: Vec<settings::controls::OptionAction> = targets
                .into_iter()
                .map(|(menu_id, caption, target)| {
                    let project_id = id.to_owned();
                    let action: Box<dyn Fn(&mut State)> = Box::new(move |s| {
                        s.request(
                            "connection",
                            json!({"id":project_id,"key":key,"target":target}),
                        )
                    });
                    (menu_id, caption, action)
                })
                .collect();
            row = row.child(
                settings::controls::select(s, p, key, &selected, choices)
                    .w_full()
                    .fill(p.card),
            );
        } else {
            row = row.child(label(selected, 12.5, p.ink).wrap_anywhere());
        }
        body = body.child(row);
    }
    let note = if editable {
        s.tr("Applies at launch. Changing a connection requires a new trust review. The .env file is unchanged.",
            "실행할 때만 적용하며 .env는 유지합니다. 연결을 바꾸면 다시 실행하기 전에 검토가 필요합니다.",
            "起動時に適用し、.env は変更しません。変更後は再度信頼の確認が必要です。")
    } else {
        s.tr(
            "Stop the site to edit connections.",
            "사이트를 중지하면 연결을 변경할 수 있습니다.",
            "接続を変更するにはサイトを停止します。",
        )
    };
    panel = panel.child(body.child(label(note, 12., p.muted).wrap()));
    panel
}

fn site_panel(s: &State, p: Palette, site: &Value) -> El {
    let name = display_name(site);
    let id = string(site, "id");
    let is_trusted = site["trusted"] == true;
    let mut actions = control_row()
        .gap(6.)
        .child(action(s, p, site, "project-action"))
        .child(log_action(s, p, id, name, "open-log"));
    if is_trusted {
        let key = id.to_owned();
        actions = actions.child(button("open-env", ".env", p, move |s| {
            environment::open(s, &key)
        }));
    }
    let phase = startup_status(s, p, site);
    let status = if let Some((text, _)) = phase {
        text.into()
    } else if site["route_unavailable"] == true {
        s.tr("Receiver unavailable", "수신 대상 없음", "受信先なし")
            .into()
    } else if site["route_target_id"].is_string() && is_trusted {
        s.tr("Forwarding", "다른 워크트리로 전달", "転送中").into()
    } else if is_trusted {
        short_status(s, site)
    } else {
        s.tr(
            "Review before first run",
            "첫 실행 전 검토",
            "初回実行時に確認",
        )
        .into()
    };
    let status_label = if let Some((_, color)) = phase {
        bold(status, 12., color)
    } else {
        label(status, 12., p.muted)
    };
    actions = actions.child(status_label.key("project-status").grow(1.).min_w(0.));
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
    if let Some(routes) = routes::panel(s, p, site) {
        info = info.child(routes);
    }
    info = runtime_details(s, p, site, info);
    if site["worker_of"].is_null()
        && matches!(
            string(site, "runtime"),
            "process" | "docker" | "docker-php" | "docker-php-mix"
        )
    {
        info = info.child(connection_panel(s, p, site));
    }
    if let Some(error) = site["startup_error"]
        .as_str()
        .filter(|e| !e.is_empty() && s.warning.as_deref() != Some(*e))
    {
        info = info.child(
            label(error, 12., p.red)
                .key("startup-error")
                .wrap_anywhere(),
        );
    }
    if site["running"] != true
        && site["starting"] != true
        && site["stopping"] != true
        && let Some(options) = site["runtime_options"].as_array().filter(|v| !v.is_empty())
    {
        let automatic = s.tr("Automatic", "자동", "自動");
        let selected = site["runtime_override"]
            .as_str()
            .map(|v| runtime_title(s, v))
            .unwrap_or(automatic);
        let project_id = id.to_owned();
        let mut choices: Vec<settings::controls::OptionAction> = vec![(
            "auto".into(),
            automatic.into(),
            Box::new(move |s| s.request("runtime", json!({"id":project_id,"runtime":null}))),
        )];
        for option in options.iter().filter_map(|v| v.as_str()) {
            let choice = option.to_owned();
            let project_id = id.to_owned();
            choices.push((
                choice.clone(),
                runtime_title(s, &choice).to_owned(),
                Box::new(move |s| s.request("runtime", json!({"id":project_id,"runtime":choice}))),
            ));
        }
        let hint = s.tr(
            "Changing the runtime revokes trust. Review the project before starting again.",
            "실행 방식을 바꾸면 신뢰가 해제됩니다. 다시 시작하기 전에 프로젝트를 검토하세요.",
            "実行方式を変更すると信頼が解除されます。再起動前にプロジェクトを確認してください。",
        );
        info = info
            .child(
                control_row()
                    .key("runtime-choice")
                    .gap(4.)
                    .child(
                        label(s.tr("Runtime", "실행 방식", "実行方式"), 12.5, p.ink)
                            .min_w(0.)
                            .grow(1.),
                    )
                    .child(settings::controls::select(
                        s,
                        p,
                        "site-runtime",
                        selected,
                        choices,
                    )),
            )
            .child(label(hint, 12., p.muted).key("runtime-hint").wrap());
    }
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
        control_row()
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
        info = info.child(el().h(1.).fill(p.line));
        if let Some(docs) = site["open_url"].as_str() {
            let caption = format!("Swagger UI  ·  {}", string(site, "open_path"));
            info = info
                .child(copy_line(s, p, &caption, docs, true).key("open-api-docs"))
                .child(copy_line(s, p, url, url, false).key("api-origin"));
        } else {
            info = info.child(copy_line(s, p, url, url, true));
        }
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
                control_row()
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
                startup_status(s, p, dependency)
                    .map_or_else(|| short_status(s, dependency), |(status, _)| status.into())
            } else {
                s.tr("Review", "검토 필요", "要確認").into()
            };
            info = info.child(
                control_row()
                    .key(format!("dependency-{id}"))
                    .role("button")
                    .focusable(true)
                    .label(title.to_owned())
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
        info = info
            .child(el().key("trust-divider").h(1.).fill(p.line))
            .child(danger(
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
    let mut header = control_row().gap(6.);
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
    } else if let Some(host) = node.strip_prefix("unrouted:") {
        col()
            .gap(9.)
            .child(panel_title(
                s,
                p,
                s.tr("Unregistered site", "미등록 사이트", "未登録のサイト"),
            ))
            .child(copy_line(s, p, host, host, false).key("unregistered-host"))
            .child(
                label(
                    s.tr(
                        "No site matched this address when the request arrived.",
                        "요청 당시 이 주소에 연결된 사이트가 없었습니다.",
                        "リクエスト時にこのアドレスに対応するサイトがありませんでした。",
                    ),
                    12.,
                    p.muted,
                )
                .wrap(),
            )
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
        details = runtime_details(s, p, site, details);
        if let Some(bindings) = site["connections"].as_object() {
            for (key, target) in bindings {
                details = details.child(
                    label(
                        format!(
                            "{key} → {}",
                            binding_name(
                                s,
                                string(site, "runtime").starts_with("docker"),
                                target.as_str().unwrap_or("")
                            )
                        ),
                        12.,
                        p.ink,
                    )
                    .wrap(),
                );
            }
        }
        if site["local_https"] == true {
            details = details.child(label(
                s.tr(
                    "Use the local CA and relay HTTPS to trusted sites through nginx:stable-alpine",
                    "로컬 인증서를 사용하고 nginx:stable-alpine을 통해 신뢰한 사이트에 HTTPS 요청 전달",
                    "ローカル CA と nginx:stable-alpine を使用して信頼済みサイトに HTTPS 接続",
                ),
                12.,
                p.ink,
            ).wrap());
        }
        if site["asset_build"].is_string() {
            details=details.child(label(s.tr(
                "Missing Mix files will be built in Docker. The build installs locked dependencies and runs the frontend script with read-only source files.",
                "누락된 Mix 파일은 Docker에서 빌드합니다. 잠금 파일에 지정된 패키지를 설치하고 소스를 읽기 전용으로 연결해 프런트엔드 스크립트를 실행합니다.",
                "不足した Mix ファイルは Docker でビルドします。ロックファイルの依存関係をインストールし、ソースを読み取り専用で接続してビルドを実行します。"
            ),12.,p.muted).wrap());
        }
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
        let guidance = if site["asset_build"].is_string() || site["runtime"] == "docker-php" {
            s.tr(
                "Review the Dockerfile before trusting this checkout. The app can write to storage and bootstrap/cache.",
                "신뢰하기 전에 Dockerfile을 검토하세요. 앱은 storage와 bootstrap/cache에 쓸 수 있습니다.",
                "信頼する前に Dockerfile を確認してください。アプリは storage と bootstrap/cache に書き込めます。",
            )
        } else if site["worker_of"].is_string() {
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
        let controls = control_row().gap(8.).child(spacer()).child(button(
            "cancel-trust",
            s.tr("Cancel", "취소", "キャンセル"),
            p,
            |s| s.navigate(Page::Traffic),
        ));
        let controls = if s.busy {
            controls.child(
                label(s.tr("Working…", "처리 중…", "処理中…"), 13., p.muted).key("trust-pending"),
            )
        } else {
            controls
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
                    move |s| {
                        s.navigate(Page::Traffic);
                        s.request("trust", json!({"id":id}));
                    },
                ))
        };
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
    let Some(data) = s.projects.log.as_ref() else {
        return col()
            .key("logs-empty")
            .center()
            .gap(10.)
            .child(icon("log", 26., p.muted))
            .child(label(
                s.tr(
                    "Select a project or service to view its logs.",
                    "로그를 볼 프로젝트나 서비스를 선택하세요.",
                    "ログを表示するプロジェクトまたはサービスを選択します。",
                ),
                13.,
                p.muted,
            ))
            .child(button(
                "choose-log-target",
                s.tr("Find project", "프로젝트 찾기", "プロジェクトを検索"),
                p,
                State::open_palette,
            ));
    };
    let title = data.title.as_str();
    let lines = Some(data.text.as_str())
        .filter(|t| !t.is_empty())
        .unwrap_or(s.tr("No logs yet", "로그가 없습니다.", "ログはありません。"));
    col()
        .fill(p.card)
        .padding(16.)
        .gap(12.)
        .child(
            control_row()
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
pub fn edit_folder(s: &mut State, path: String) {
    let depth = s.snapshot["roots"]
        .as_array()
        .and_then(|roots| roots.iter().find(|root| root["path"] == path))
        .and_then(|root| root["depth"].as_u64())
        .unwrap_or(2);
    s.projects.path = TextEdit::new(path);
    s.projects.depth = depth.min(8) as usize;
    s.projects.manual_folder = true;
    s.next_focus = Some("root-path");
}

pub(crate) fn settings(s: &State, p: Palette) -> El {
    let header = control_row()
        .gap(10.)
        .child(
            label(
                s.tr(
                    "Review detected apps and Git worktrees before adding a folder.",
                    "폴더를 선택하면 등록하기 전에 앱과 Git 작업 트리를 확인할 수 있습니다.",
                    "登録前に検出されたアプリと Git ワークツリーを確認できます。",
                ),
                13.,
                p.muted,
            )
            .grow(1.)
            .min_w(0.)
            .wrap(),
        )
        .child(primary(
            "browse",
            s.tr("Choose folder…", "Finder에서 폴더 선택…", "フォルダを選択…"),
            p,
            State::pick_folder,
        ));
    let mut body = col().gap(14.).child(header);
    if s.projects.manual_folder {
        body = body.child(manual_folder(s, p));
    } else {
        body = body.child(control_row().child(button(
            "manual-folder",
            s.tr("Enter path manually", "경로 직접 입력", "パスを手動で入力"),
            p,
            |s| edit_folder(s, String::new()),
        )));
    }
    let Some(roots) = s.snapshot["roots"]
        .as_array()
        .filter(|roots| !roots.is_empty())
    else {
        return body;
    };
    let mut folders = settings::panel(p);
    for (index, root) in roots.iter().enumerate() {
        if index > 0 {
            folders = folders.child(
                el().key(format!("folder-divider-{index}"))
                    .h(1.)
                    .fill(p.line),
            );
        }
        let folder = string(root, "path").to_owned();
        let depth = root["depth"].as_u64().unwrap_or(2);
        let mut line = control_row()
            .w_full()
            .gap(11.)
            .child(icon("folder", 21., p.accent))
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .gap(3.)
                    .child(
                        label(&folder, 13., p.ink)
                            .truncate_middle()
                            .help(folder.clone())
                            .selectable(true),
                    )
                    .child(
                        label(
                            if depth == 0 {
                                s.tr(
                                    "Selected folder only",
                                    "선택한 폴더만",
                                    "選択したフォルダのみ",
                                )
                                .to_owned()
                            } else {
                                match s.lang {
                                    crate::Language::English if depth == 1 => {
                                        "Include direct subfolders".into()
                                    }
                                    crate::Language::English => {
                                        format!("Include up to {depth} levels of subfolders")
                                    }
                                    crate::Language::Korean => {
                                        format!("하위 폴더 {depth}단계까지 검색")
                                    }
                                    crate::Language::Japanese => {
                                        format!("サブフォルダを {depth} 階層まで検索")
                                    }
                                }
                            },
                            11.5,
                            p.muted,
                        )
                        .wrap(),
                    ),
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
            folders = folders.child(line).child(
                label(
                    s.tr(
                        "Projects here will stop. Files are kept.",
                        "이 폴더의 프로젝트는 중지되고 파일은 유지됩니다.",
                        "ここにあるプロジェクトは停止します。ファイルは残ります。",
                    ),
                    12.,
                    p.orange,
                )
                .wrap(),
            );
        } else {
            let edit = folder.clone();
            line = line
                .child(button(
                    format!("edit-{folder}"),
                    s.tr("Edit", "편집", "編集"),
                    p,
                    move |s| edit_folder(s, edit.clone()),
                ))
                .child(button(
                    format!("remove-{folder}"),
                    s.tr("Unregister", "등록 해제", "登録解除"),
                    p,
                    move |s| s.projects.removing = Some(folder.clone()),
                ));
            folders = folders.child(line);
        }
    }
    body.child(folders)
}

fn manual_folder(s: &State, p: Palette) -> El {
    let mut levels = control_row().gap(2.).padding(3.).radius(8.).fill(p.sidebar);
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
    let folders = settings::panel(p)
        .child(
            field(
                "root-path",
                &s.projects.path,
                s.tr("Folder path", "폴더 경로", "フォルダのパス"),
                p,
                path,
            )
            .w_full(),
        )
        .child(settings::setting(
            p,
            s.tr("Scan depth", "검색 깊이", "検索の深さ"),
            levels,
        ))
        .child(
            control_row()
                .gap(8.)
                .child(spacer())
                .child(button(
                    "cancel-edit-folder",
                    s.tr("Cancel", "취소", "キャンセル"),
                    p,
                    |s| s.projects.finish_edit(),
                ))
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
    folders.child(label(help, 12., p.muted).wrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_respect_folder_boundaries_branch_domain_and_search() {
        let p = json!({"name":"App","path":"/work/app","branch":"topic/fix","domain":"app.localhost","framework":"Rust","running":true});
        assert!(matches_query(&p, "rust topic"));
        assert!(matches_query(&p, "app.localhost"));
        assert!(!matches_query(&p, "other"));
    }
    #[test]
    fn sidebar_entries_preserve_project_ids_and_filter_workers() {
        let state = State {
            snapshot: json!({"projects": [
                {"id":"running", "name":"App", "running":true},
                {"id":"stopped", "name":"Other", "running":false},
                {"id":"worker", "name":"Jobs", "worker_of":"running"}
            ]}),
            ..Default::default()
        };
        let keys: Vec<_> = entries(&state, false)
            .iter()
            .map(|entry| entry.key(&state))
            .collect();
        assert!(keys.contains(&"project-running".to_owned()));
        assert!(keys.contains(&"project-stopped".to_owned()));
        assert!(!keys.contains(&"project-worker".to_owned()));
    }

    #[test]
    fn hierarchy_uses_paths_and_running_filter_keeps_group() {
        let mut state = State {
            snapshot: json!({"projects": [
                {"id":"a", "name":"web", "repository_path":"/one/repo", "checkout_path":"/one/repo", "running":true},
                {"id":"b", "name":"api", "repository_path":"/one/repo", "checkout_path":"/one/repo", "running":false},
                {"id":"c", "name":"web", "repository_path":"/two/repo", "checkout_path":"/two/repo", "running":false}
            ]}),
            ..Default::default()
        };
        let keys = |s: &State| {
            entries(s, false)
                .iter()
                .map(|e| e.key(s))
                .collect::<Vec<_>>()
        };
        assert!(keys(&state).contains(&"group-repo:/one/repo".into()));
        assert!(keys(&state).contains(&"group-repo:/two/repo".into()));
        assert!(keys(&state).contains(&"group-checkout:/one/repo".into()));
        state.projects.filter = Filter::Running;
        assert!(keys(&state).contains(&"project-a".into()));
        assert!(!keys(&state).contains(&"project-b".into()));
        state.projects.filter = Filter::All;
        state.layout.folded_projects.insert("repo:/one/repo".into());
        assert!(!keys(&state).contains(&"project-a".into()));
        reveal(&mut state, "a");
        assert!(keys(&state).contains(&"project-a".into()));
    }

    #[test]
    fn active_filter_includes_starting_and_stopping_projects() {
        let mut state = State {
            snapshot: json!({"projects":[
                {"id":"start","name":"api","starting":true},
                {"id":"stop","name":"web","stopping":true},
                {"id":"failed","name":"failed","startup_error":"failed"}]}),
            ..Default::default()
        };
        state.projects.filter = Filter::Running;
        let keys: Vec<_> = entries(&state, false)
            .iter()
            .map(|entry| entry.key(&state))
            .collect();
        assert!(keys.contains(&"project-start".to_owned()));
        assert!(keys.contains(&"project-stop".to_owned()));
        assert!(!keys.contains(&"project-failed".to_owned()));
        assert_eq!(
            startup_status(&state, Palette::new(false), &state.snapshot["projects"][2])
                .unwrap()
                .0,
            state.tr("Failed", "시작 실패", "起動失敗")
        );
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
