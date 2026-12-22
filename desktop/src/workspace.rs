use crate::{
    Page, State, design::*, environment, jump, projects, services, settings, traffic, usage,
};
use rune::{Color, Drag, El, Phase, Tx, col, el, spacer};

fn item(
    key: &'static str,
    glyph: &'static str,
    title: &'static str,
    hint: &str,
    icon_only: bool,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    if icon_only {
        return tool(key, glyph, &format!("{title}  {hint}"), p, action);
    }
    control_row()
        .key(key)
        .role("button")
        .label(title)
        .help(format!("{title}  {hint}"))
        .focusable(true)
        .h(31.)
        .gap(6.)
        .px(7.)
        .hover(p.hover)
        .radius(7.)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            action(s);
            s.finish_action(tx);
        })
        .child(icon(glyph, 16., p.ink))
        .child(bold(title, 12.5, p.ink))
        .child(
            label(hint, 11., p.muted)
                .px(4.)
                .py(3.)
                .fill(p.sidebar)
                .radius(4.),
        )
}

fn status(s: &State, p: Palette, w: f32) -> El {
    let mut count = 0;
    let mut running = 0;
    for site in projects::sites(s)
        .iter()
        .filter(|p| !p["worker_of"].is_string())
    {
        count += 1;
        if site["running"] == true {
            running += 1;
        }
    }
    let summary = match s.lang {
        crate::Language::Korean => format!("사이트 {count}개 중 {running}개 켜짐"),
        crate::Language::Japanese => format!("{count} サイト中 {running} 件起動中"),
        _ => format!("{running} of {count} sites running"),
    };
    let mut bar = control_row()
        .key("workspace-status")
        .w_full()
        .h(30.)
        .px(11.)
        .gap(12.)
        .fill(p.bg);
    if w >= 820. && s.layout.font_size <= 16 {
        bar = bar.child(label(summary, 11., p.muted));
    }
    if !s.updater.open
        && matches!(
            s.updater.phase,
            crate::updates::Phase::Available
                | crate::updates::Phase::Ready
                | crate::updates::Phase::Downloading(_)
        )
    {
        bar = bar.child(
            button(
                "update-badge",
                format!(
                    "{} {}",
                    s.tr("Update", "업데이트", "アップデート"),
                    s.updater.version
                ),
                p,
                crate::updates::show,
            )
            .h(23.),
        );
    }
    let starting: Vec<_> = projects::sites(s)
        .iter()
        .filter(|site| !site["worker_of"].is_string() && site["starting"] == true)
        .collect();
    if let Some(site) = starting.first() {
        let name = projects::display_name(site);
        let mut text = format!("{} · {}", s.tr("Starting", "시작 중", "起動中"), name);
        if starting.len() > 1 {
            text.push_str(&format!(" +{}", starting.len() - 1));
        }
        let detail = starting
            .iter()
            .map(|site| projects::display_name(site))
            .collect::<Vec<_>>()
            .join("\n");
        bar = bar.child(
            label(text, 11., p.orange)
                .key("starting-sites")
                .help(detail)
                .min_w(0.)
                .max_w(220.),
        );
    }
    if w > 985. {
        let (title, color) = match s.services.data()["docker"].as_bool() {
            Some(true) => (
                s.tr("Docker connected", "Docker 연결됨", "Docker 接続済み"),
                p.green,
            ),
            Some(false) => (
                s.tr("Docker offline", "Docker 꺼짐", "Docker 未接続"),
                p.muted,
            ),
            None => ("Docker", p.muted),
        };
        let hint = match s.snapshot["tracking"]["status"].as_str() {
            Some("unavailable") => s.tr(
                "TCP unavailable. Check the local BusyBox image.",
                "TCP 추적을 사용할 수 없습니다. 로컬 BusyBox 이미지를 확인하세요.",
                "TCP 監視に利用する BusyBox イメージを確認してください。",
            ),
            Some("active") => s.tr(
                "Tracking direct connections",
                "컨테이너 간 직접 연결 추적 중",
                "直接接続を監視中",
            ),
            Some("partial") => s.tr(
                "Some TCP connections cannot be observed.",
                "일부 TCP 연결을 추적할 수 없습니다.",
                "一部の TCP 接続は監視できません。",
            ),
            _ => title,
        };
        bar = bar.child(
            control_row()
                .gap(5.)
                .px(4.)
                .help(hint)
                .child(el().size(6., 6.).radius(3.).fill(color))
                .child(
                    label(
                        s.services.data()["engine"]["name"]
                            .as_str()
                            .unwrap_or(title),
                        12.,
                        p.muted,
                    )
                    .max_w(146.),
                ),
        );
    }
    if s.page == Page::Traffic {
        let (hint, glyph, caption) = if s.traffic.frozen {
            (
                s.tr("Show new requests", "새 요청 표시 재개", "新着表示を再開"),
                "play",
                s.tr("Paused", "일시정지", "一時停止"),
            )
        } else {
            (
                s.tr(
                    "Pause display only",
                    "새 요청 표시 일시정지",
                    "新着の表示を一時停止",
                ),
                "pause",
                s.tr("Live", "실시간", "ライブ"),
            )
        };
        let tint = if s.traffic.frozen { p.orange } else { p.green };
        bar = bar.child(
            control_row()
                .key("toggle-feed")
                .role("button")
                .focusable(true)
                .h(26.)
                .gap(4.)
                .px(5.)
                .help(hint)
                .label(hint)
                .hover(p.hover)
                .radius(5.)
                .child(icon(glyph, 13., tint))
                .child(bold(caption, 11., tint))
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.toggle_feed();
                    s.finish_action(tx);
                }),
        );
        let mut requests = 0;
        let mut errors = 0;
        for event in s.snapshot["events"].as_array().into_iter().flatten() {
            if event["kind"] == "tls" {
                errors += 1;
            } else if event["kind"] != "tcp" {
                requests += 1;
                errors += usize::from(event["status"].as_u64().is_some_and(|v| v >= 400));
            }
        }
        bar = bar.child(label(format!("HTTP {requests}"), 11., p.muted));
        if errors > 0 {
            bar = bar.child(label(
                format!("{} {errors}", s.tr("Failed", "실패", "失敗")),
                11.,
                p.red,
            ));
        }
    }
    bar = bar.child(spacer());
    if s.busy && starting.is_empty() && w > 860. {
        bar = bar.child(label(s.tr("Working…", "처리 중…", "処理中…"), 11., p.muted));
    }
    if s.copied_until.is_some() {
        bar = bar.child(label(
            s.tr("Copied", "복사됨", "コピーしました"),
            11.,
            p.green,
        ));
    }
    if s.page == Page::Traffic {
        let title = s.tr(
            "Export filtered history",
            "필터링한 기록 내보내기",
            "絞り込んだ履歴を書き出す",
        );
        bar = bar.child(
            control_row()
                .key("export-traffic")
                .role("button")
                .focusable(true)
                .label(title)
                .help(title)
                .size(26., 26.)
                .center()
                .radius(5.)
                .hover(p.hover)
                .child(icon("export", 15., p.muted))
                .on_press(traffic::export::choose),
        );
    }
    bar.child(usage::header(s, p, w < 720.))
}

fn toolbar(s: &State, p: Palette, w: f32) -> El {
    let mut modes = control_row()
        .key("workspace-modes")
        .padding(2.)
        .gap(1.)
        .radius(8.)
        .fill(p.sidebar);
    for (key, title, active, action) in [
        (
            "view-traffic",
            s.tr("Traffic", "트래픽", "フロー"),
            s.page != Page::Logs && !s.traffic.expanded,
            State::show_traffic as fn(&mut State),
        ),
        (
            "view-requests",
            s.tr("Requests", "요청", "リクエスト"),
            s.page != Page::Logs && s.traffic.expanded,
            State::show_requests,
        ),
        (
            "view-logs",
            s.tr("Logs", "로그", "ログ"),
            s.page == Page::Logs,
            State::show_logs,
        ),
    ] {
        modes = modes.child(choice(key, title, active, p, action));
    }
    let bar = control_row()
        .key("toolbar")
        .window_drag()
        .w_full()
        .h(48.)
        .px(10.)
        .gap(7.)
        .fill(p.card)
        .child(tool(
            "toggle-sidebar",
            "sidebar",
            s.tr("Toggle sidebar", "사이드바 전환", "サイドバー切替"),
            p,
            State::toggle_sidebar,
        ))
        .child(modes)
        .child(spacer());
    let minutes = s.snapshot["idle_minutes"].as_u64().unwrap_or(20);
    let idle = if minutes == 0 {
        s.tr("Always on", "계속 켜 두기", "常時起動").to_string()
    } else {
        format!(
            "{} {minutes}{}",
            s.tr("Auto-stop", "자동 종료", "自動停止"),
            s.tr(" min", "분", "分")
        )
    };
    let mut auto = control_row()
        .key("open-idle")
        .role("button")
        .label(idle.clone())
        .help(idle.clone())
        .focusable(true)
        .h(30.)
        .px(5.)
        .gap(4.)
        .radius(6.)
        .hover(p.hover)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.navigate(Page::Settings);
            s.settings = settings::Tab::Runtime;
            s.finish_action(tx);
        });
    if w > 780. && s.layout.font_size <= 16 {
        auto = auto.child(bold(idle, 12., p.ink));
    } else {
        auto = auto.child(icon("timer", 16., p.ink));
    }
    bar.child(auto)
        .child(item(
            "open-palette",
            "search",
            s.tr("Quick search", "빠른 검색", "クイック検索"),
            &s.layout.shortcuts[0],
            w < 790. || s.layout.font_size > 16,
            p,
            State::open_palette,
        ))
        .child(item(
            "nav-settings",
            "settings",
            s.tr("Settings", "설정", "設定"),
            &s.layout.shortcuts[1],
            w < 790. || s.layout.font_size > 16,
            p,
            |s| s.toggle(Page::Settings),
        ))
        .child(tool(
            "refresh",
            "refresh",
            s.tr("Rescan folders", "폴더 다시 검색", "フォルダを再検索"),
            p,
            State::refresh,
        ))
}

fn dialog(s: &State, p: Palette, w: f32, h: f32) -> El {
    let (max_w, max_h) = match s.page {
        Page::Traffic => unreachable!(),
        Page::Services => (1030., 704.),
        Page::Settings => (
            s.layout.settings_size[0].max(716.),
            s.layout.settings_size[1].max(424.),
        ),
        Page::Jump => (611., 493.),
        Page::Import => (620., 496.),
        Page::Logs => unreachable!(),
        Page::Trust => (515., 322.),
        Page::Usage => (660., 500.),
        Page::Environment => (880., 613.),
    };
    let width = max_w.min(w - 42.);
    let height = max_h.min(h - 58.);
    let (dx, dy) = ((w - width) / 2., (h - height) / 2.);
    let (x, y) = if s.page == Page::Settings {
        (
            (dx + s.settings_offset[0]).clamp(6., w - width - 6.),
            (dy + s.settings_offset[1]).clamp(7., h - height - 7.),
        )
    } else {
        (dx, dy)
    };
    let mut content = match s.page {
        Page::Services => col()
            .fill(p.bg)
            .child(
                control_row()
                    .key("services-title")
                    .px(15.)
                    .h(47.)
                    .gap(9.)
                    .fill(p.card)
                    .child(icon("database", 17., p.accent))
                    .child(bold(
                        s.tr("Local services", "서비스 관리", "ローカルサービス"),
                        16.,
                        p.ink,
                    ))
                    .child(spacer())
                    .child(tool(
                        "service-sync",
                        "refresh",
                        s.tr("Refresh", "새로 읽기", "再読み込み"),
                        p,
                        State::refresh,
                    ))
                    .child(tool(
                        "close-services",
                        "close",
                        s.tr("Close", "닫기", "閉じる"),
                        p,
                        |s| s.navigate(Page::Traffic),
                    )),
            )
            .child(el().h(1.).fill(p.line))
            .child(services::view(s, p, width).w(width).h(height - 48.)),
        Page::Settings => settings::view(s, p, width, height),
        Page::Usage => usage::view(s, p, width, height),
        Page::Logs => unreachable!(),
        Page::Jump => jump::view(s, p),
        Page::Import => crate::import::view(s, p, width, height),
        Page::Environment => environment::view(s, p, width, height),
        Page::Trust => projects::review(s, p),
        Page::Traffic => unreachable!(),
    };
    if s.page == Page::Settings {
        content = content
            .child(
                el().key("drag-settings")
                    .absolute(187., 0.)
                    .size((width - 252.).max(1.), 42.)
                    .on_double_press(|s: &mut State, tx: &mut Tx| {
                        s.settings_offset = [0., 0.];
                        s.layout.settings_size = crate::layout::Layout::default().settings_size;
                        s.save_layout();
                        tx.instant();
                    })
                    .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
                        tx.instant();
                        if d.phase == Phase::Down {
                            d.data_xy = [x - dx, y - dy];
                        }
                        s.settings_offset = [
                            (d.data_xy[0] + d.dx).clamp(-dx + 6., dx - 6.),
                            (d.data_xy[1] + d.dy).clamp(-dy + 7., dy - 7.),
                        ];
                    }),
            )
            .child(
                el().key("resize-settings")
                    .absolute(width - 22., height - 22.)
                    .size(22., 22.)
                    .center()
                    .child(icon("expand", 13., p.muted))
                    .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
                        tx.instant();
                        if d.phase == Phase::Down {
                            d.data_xy = [width, height];
                        }
                        s.layout.settings_size = [
                            (d.data_xy[0] + 2. * d.dx).clamp(716., (w - 42.).max(716.)),
                            (d.data_xy[1] + 2. * d.dy).clamp(424., (h - 58.).max(424.)),
                        ];
                        if d.phase == Phase::Up {
                            s.save_layout()
                        }
                    }),
            );
    }
    if let Some(warning) = &s.warning {
        let (banner, h) = notice(s, warning, p, width - 28.);
        content = content.child(banner.absolute(14., height - h - 12.));
    }
    let sheet = content
        .key(format!("sheet-{:?}", s.page))
        .role("dialog")
        .size(width, height)
        .fill(p.card)
        .radius(14.)
        .clip_soft(14.)
        .border(1., p.line)
        .shadow(8., 28., Color::BLACK.alpha(0.16))
        .absolute(x, y);
    let sheet = if s.page == Page::Environment {
        sheet.modal_trap().on_key_preview(environment::on_key)
    } else {
        sheet.modal_tx(true, |s: &mut State, tx: &mut Tx| {
            if s.page == Page::Settings && s.rebinding.is_some() {
                s.rebinding = None;
            } else if s.page != Page::Services || !s.services.escape() {
                s.dismiss_dialog();
            }
            s.finish_action(tx);
        })
    };
    el().key("shade")
        .absolute(0., 0.)
        .size(w, h)
        .fill(Color::BLACK.alpha(0.27))
        .child(sheet)
}

fn notice(s: &State, message: &str, p: Palette, w: f32) -> (El, f32) {
    let font = s.layout.font_size as f32;
    let available = (w - 100.).max(100.);
    let lines = message
        .lines()
        .take(3)
        .map(|line| {
            let width = line
                .chars()
                .take(1_024)
                .map(|c| if c.is_ascii() { 0.57 } else { 1. })
                .sum::<f32>()
                * font;
            (width / available).ceil().max(1.) as usize
        })
        .sum::<usize>()
        .clamp(1, 3);
    let h = (font * 1.5 * lines as f32 + 18.).ceil().max(44.);
    let background = Color::srgb(if p.dark { 0x39272c } else { 0xfff3f3 });
    let banner = control_row()
        .key("notice")
        .role("alert")
        .w(w)
        .h(h)
        .px(12.)
        .gap(10.)
        .fill(background)
        .border(1., p.red.alpha(0.31))
        .radius(9.)
        .child(icon("alert", 18., p.red).key("notice-icon"))
        .child(
            label(message, 13., p.red)
                .key("notice-message")
                .wrap_anywhere()
                .max_lines(lines)
                .selectable(true)
                .help(message.to_owned())
                .min_w(0.)
                .grow(1.),
        )
        .child(tool(
            "dismiss-warning",
            "close",
            s.tr("Dismiss", "닫기", "閉じる"),
            p,
            |s| s.warning = None,
        ));
    (banner, h)
}

pub fn view(s: &State, p: Palette, w: f32, h: f32, animate: bool) -> El {
    let compact = s.layout.collapsed;
    let max_width = (w * 0.41).min(458.).min(w - 505.).max(198.);
    let side = if compact {
        78.
    } else {
        s.layout.sidebar_width.clamp(198., max_width)
    };
    let main_w = w - side - 1.;
    let mut content = col()
        .key("workspace")
        .size(main_w, h)
        .child(toolbar(s, p, main_w))
        .child(el().h(1.).fill(p.line));
    let mut area_h = h - 80.;
    if let Some(warning) = &s.warning
        && matches!(s.page, Page::Traffic | Page::Logs)
    {
        let (banner, height) = notice(s, warning, p, main_w - 28.);
        let block_height = height + 20.;
        area_h -= block_height;
        content = content.child(col().size(main_w, block_height).center().child(banner));
    }
    let area = if s.page == Page::Logs {
        projects::logs(s, p)
    } else {
        traffic::view(s, p, main_w, area_h, animate)
    };
    content = content
        .child(area.size(main_w, area_h))
        .child(el().h(1.).fill(p.line))
        .child(status(s, p, main_w));
    let grip = el()
        .key("sidebar-grip")
        .absolute(side - 3., 0.)
        .size(7., h)
        .hover(p.accent.alpha(0.35))
        .on_double_press(|s: &mut State, tx: &mut Tx| {
            s.layout.collapsed = false;
            s.layout.sidebar_width = crate::layout::Layout::default().sidebar_width;
            s.save_layout();
            tx.instant();
        })
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
            tx.instant();
            if d.phase == Phase::Down {
                d.data = side;
            }
            let next = d.data + d.dx;
            s.layout.collapsed = next < 143.;
            if !s.layout.collapsed {
                s.layout.sidebar_width = next.clamp(198., max_width);
            }
            if d.phase == Phase::Up {
                s.save_layout();
            }
        });
    let mut root = rune::row()
        .key("window")
        .size(w, h)
        .fill(p.bg)
        .child(projects::sidebar(s, p, side, compact))
        .child(el().w(1.).fill(p.line))
        .child(content)
        .child(grip);
    if !matches!(s.page, Page::Traffic | Page::Logs) {
        root = root.child(dialog(s, p, w, h));
    }
    if s.updater.open {
        root = root.child(crate::update_view::dialog(s, p, w, h));
    }
    root
}
