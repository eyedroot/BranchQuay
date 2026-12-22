pub(crate) mod controls;

use crate::{Page, State, design::*};
use rune::{El, ScrollSpec, Tx, col, el};
use serde_json::json;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum Tab {
    #[default]
    Appearance,
    Flow,
    Runtime,
    Services,
    Folders,
    Mcp,
    Status,
    Shortcuts,
}

pub(crate) fn view(s: &State, p: Palette, width: f32, height: f32) -> El {
    let rail_width = 180. + 7. * s.layout.font_size.saturating_sub(13) as f32;
    let inset = 18.;
    let right_width = width - rail_width - 2. * inset;
    let tabs = [
        (
            Tab::Appearance,
            "settings-appearance",
            s.tr("Appearance", "모양", "外観"),
        ),
        (
            Tab::Flow,
            "settings-flow",
            s.tr("Flow & requests", "흐름과 요청", "フローとリクエスト"),
        ),
        (
            Tab::Runtime,
            "settings-runtime",
            s.tr("Runtime", "실행", "実行"),
        ),
        (Tab::Services, "settings-services", "Docker"),
        (
            Tab::Folders,
            "settings-folders",
            s.tr("Project folders", "프로젝트 폴더", "プロジェクトフォルダ"),
        ),
        (Tab::Mcp, "settings-mcp", "MCP"),
        (
            Tab::Status,
            "settings-status",
            s.tr("Installation", "설치 상태", "インストール状況"),
        ),
        (
            Tab::Shortcuts,
            "settings-shortcuts",
            s.tr("Shortcuts", "단축키", "ショートカット"),
        ),
    ];
    let mut heading = "";
    let mut rail = col()
        .w(rail_width)
        .h(height)
        .padding(14.)
        .gap(6.)
        .fill(p.sidebar)
        .child(
            control_row()
                .h(38.)
                .child(bold(s.tr("Settings", "설정", "設定"), 17., p.ink)),
        );
    for ((tab, key, title), symbol) in tabs.into_iter().zip([
        "eye", "traffic", "timer", "box", "folder", "link", "check", "keyboard",
    ]) {
        if s.settings == tab {
            heading = title;
        }
        rail = rail.child(
            control_row()
                .key(key)
                .role("button")
                .focusable(true)
                .label(title)
                .checked(s.settings == tab)
                .min_h(34.)
                .px(10.)
                .gap(9.)
                .radius(7.)
                .fill(if s.settings == tab {
                    p.soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(p.hover)
                .child(icon(
                    symbol,
                    16.,
                    if s.settings == tab { p.accent } else { p.muted },
                ))
                .child(
                    label(title, 13., if s.settings == tab { p.accent } else { p.ink })
                        .min_w(0.)
                        .grow(1.)
                        .wrap(),
                )
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.certificates.cancel_confirmation();
                    s.settings = tab;
                    if tab == Tab::Status {
                        crate::installation::check_tools(s);
                    }
                    s.rebinding = None;
                    s.finish_action(tx);
                }),
        );
    }
    let body = match s.settings {
        Tab::Appearance => appearance(s, p, right_width),
        Tab::Flow => flow(s, p),
        Tab::Runtime => runtime(s, p),
        Tab::Folders => crate::projects::settings(s, p),
        Tab::Services => services(s, p),
        Tab::Mcp => crate::installation::mcp(s, p),
        Tab::Status => crate::installation::view(s, p),
        Tab::Shortcuts => crate::shortcuts::view(s, p),
    };
    rune::row()
        .size(width, height)
        .fill(p.card)
        .child(rail)
        .child(
            col()
                .w(width - rail_width)
                .h(height)
                .padding(inset)
                .gap(12.)
                .child(
                    control_row()
                        .h(CONTROL_HEIGHT)
                        .child(
                            bold(heading, 18., p.ink)
                                .key("settings-title")
                                .grow(1.)
                                .min_w(0.),
                        )
                        .child(tool(
                            "close-settings",
                            "close",
                            s.tr("Close", "닫기", "閉じる"),
                            p,
                            |s| s.navigate(Page::Traffic),
                        )),
                )
                .child(
                    col()
                        .key(format!("settings-scroll-{:?}", s.settings))
                        .w(right_width)
                        .grow(1.)
                        .min_h(0.)
                        .scroll(ScrollSpec::default())
                        .child(
                            body.key(format!("settings-body-{:?}", s.settings))
                                .w(right_width),
                        ),
                ),
        )
}

fn theme_preview(i: usize, width: f32, selected: bool, p: Palette) -> El {
    let preview = crate::layout::Layout {
        theme: i,
        ..Default::default()
    }
    .colors(p.dark);
    let (rail, body) = if i == 0 {
        (Palette::new(false), Palette::new(true))
    } else {
        (preview, preview)
    };
    let w = width - 8.;
    let split = (w * if i == 0 { 0.5 } else { 0.32 }).round();
    let content = w - split - 12.;
    let shapes = rune::Shape::new()
        .rounded_rect([0., 0., w, 46.], 5., body.bg)
        .rounded_rect_corners([0., 0., split, 46.], [5., 0., 0., 5.], rail.sidebar)
        .rect([split, 0., 1., 46.], body.line)
        .rounded_rect([5., 9., split - 10., 3.], 1.5, rail.muted.alpha(0.5))
        .rounded_rect([4., 18., split - 8., 7.], 3., rail.accent)
        .rounded_rect([5., 31., split - 12., 3.], 1.5, rail.muted.alpha(0.5))
        .rounded_rect(
            [split + 6., 10., content * 0.6, 4.],
            2.,
            body.ink.alpha(0.76),
        )
        .rounded_rect([split + 6., 21., content, 3.], 1.5, body.muted.alpha(0.42))
        .rounded_rect(
            [split + 6., 30., content * 0.75, 3.],
            1.5,
            body.muted.alpha(0.42),
        );
    let mut frame = el()
        .key(format!("theme-preview-{i}"))
        .size(width, 54.)
        .radius(9.)
        .border(
            2.,
            if selected {
                p.accent
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .center()
        .child(
            el().size(w, 46.)
                .radius(5.)
                .child(rune::canvas(shapes).size(w, 46.))
                .child(
                    el().absolute(0., 0.)
                        .size(w, 46.)
                        .radius(5.)
                        .border(1., p.ink.alpha(0.13)),
                ),
        );
    if selected {
        frame = frame.child(
            el().key(format!("theme-check-{i}"))
                .absolute(width - 22., 32.)
                .size(18., 18.)
                .radius(9.)
                .fill(p.accent)
                .border(1.5, p.card)
                .center()
                .child(icon("check", 12., p.card)),
        );
    }
    frame
}

fn appearance(s: &State, p: Palette, width: f32) -> El {
    let names = [
        s.tr("System", "시스템", "システム"),
        s.tr("Light", "밝게", "ライト"),
        s.tr("Dark", "어둡게", "ダーク"),
        "Violet",
        "Midnight",
        "Ocean",
        "Nord",
        "Graphite",
        "Paper",
        s.tr("High contrast", "고대비", "ハイコントラスト"),
    ];
    let mut themes = col().gap(10.);
    let gap = 8.;
    let font = s.layout.font_size.saturating_sub(1) as f32;
    let minimum = names
        .iter()
        .map(|name| {
            name.chars()
                .map(|ch| if ch.is_ascii() { 0.55 } else { 1. })
                .sum::<f32>()
                * font
        })
        .fold(80., f32::max);
    let columns = (((width + gap) / (minimum + gap)) as usize).clamp(2, 5);
    let cell_width = (width + gap) / columns as f32 - gap;
    let preview_width = cell_width.min(116.).floor();
    for (row, names) in names.chunks(columns).enumerate() {
        let mut cards = control_row().gap(gap);
        for (column, &name) in names.iter().enumerate() {
            let i = row * columns + column;
            let selected = s.layout.theme == i;
            let title = if selected {
                bold(name, 12., p.accent)
            } else {
                label(name, 12., p.ink)
            };
            cards = cards.child(
                col()
                    .key(format!("theme-{i}"))
                    .role("button")
                    .checked(selected)
                    .focusable(true)
                    .label(name)
                    .w(cell_width)
                    .gap(5.)
                    .center()
                    .radius(9.)
                    .hover(p.hover)
                    .child(theme_preview(i, preview_width, selected, p))
                    .child(
                        title
                            .key(format!("theme-name-{i}"))
                            .help_when_truncated(name),
                    )
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.layout.theme = i;
                        s.save_layout();
                        s.finish_action(tx);
                    }),
            );
        }
        themes = themes.child(cards);
    }

    let ui_names: Vec<&str> = crate::design::UI_FONTS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            if i == 0 {
                s.tr("System", "시스템", "システム")
            } else {
                *name
            }
        })
        .collect();
    let mono_names: Vec<&str> = crate::design::CODE_FONTS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            if i == 0 {
                s.tr("System", "시스템", "システム")
            } else {
                *name
            }
        })
        .collect();
    let ui_fonts = controls::select(
        s,
        p,
        "select-ui-font",
        ui_names[s.layout.font_family.min(ui_names.len() - 1)],
        ui_names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                (
                    format!("ui-font-{i}"),
                    (*n).into(),
                    Box::new(move |s: &mut State| {
                        s.layout.font_family = i;
                        s.save_layout();
                    }) as Box<dyn Fn(&mut State)>,
                )
            })
            .collect(),
    );
    let mono_fonts = controls::select(
        s,
        p,
        "select-mono-font",
        mono_names[s.layout.mono_family.min(mono_names.len() - 1)],
        mono_names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                (
                    format!("mono-font-{i}"),
                    (*n).into(),
                    Box::new(move |s: &mut State| {
                        s.layout.mono_family = i;
                        s.save_layout();
                    }) as Box<dyn Fn(&mut State)>,
                )
            })
            .collect(),
    );
    let sizes = controls::select(
        s,
        p,
        "select-font-size",
        &s.layout.font_size.to_string(),
        (10..=20)
            .map(|i| {
                (
                    format!("font-{i}"),
                    i.to_string(),
                    Box::new(move |s: &mut State| {
                        s.layout.font_size = i;
                        s.save_layout();
                    }) as Box<dyn Fn(&mut State)>,
                )
            })
            .collect(),
    );
    let languages = control_row()
        .gap(5.)
        .child(choice(
            "lang-ko",
            "한국어",
            s.lang == crate::Language::Korean,
            p,
            |s| s.set_language(crate::Language::Korean),
        ))
        .child(choice(
            "lang-ja",
            "日本語",
            s.lang == crate::Language::Japanese,
            p,
            |s| s.set_language(crate::Language::Japanese),
        ))
        .child(choice(
            "lang-en",
            "English",
            s.lang == crate::Language::English,
            p,
            |s| s.set_language(crate::Language::English),
        ));
    let controls = panel(p)
        .child(setting(p, s.tr("Font", "글꼴", "フォント"), ui_fonts))
        .child(setting(
            p,
            s.tr("Monospaced font", "고정폭 글꼴", "等幅フォント"),
            mono_fonts,
        ))
        .child(setting(
            p,
            s.tr("Text size", "글자 크기", "文字サイズ"),
            sizes,
        ))
        .child(setting(p, s.tr("Language", "언어", "言語"), languages))
        .child(el().h(1.).fill(p.line))
        .child(toggle(
            "appearance-dense",
            s.tr("Compact rows", "촘촘하게 표시", "行をコンパクトに"),
            s.layout.dense,
            p,
            |s| s.layout.dense = !s.layout.dense,
        ))
        .child(motion_toggle(s, p, "appearance-motion"));
    col()
        .gap(9.)
        .child(label(s.tr("Theme", "테마", "テーマ"), 13., p.muted))
        .child(themes)
        .child(controls)
}

pub(crate) fn panel(p: Palette) -> El {
    group(p).padding(12.).gap(7.).radius(10.).fill(p.bg)
}

pub(crate) fn setting(p: Palette, title: impl Into<String>, control: El) -> El {
    control_row()
        .w_full()
        .gap(10.)
        .min_h(32.)
        .child(label(title, 13., p.ink).grow(1.).min_w(0.).wrap_anywhere())
        .child(control)
}

pub(crate) fn trailing(control: El) -> El {
    control_row().child(rune::spacer()).child(control)
}

fn motion_toggle(s: &State, p: Palette, key: &'static str) -> El {
    toggle(
        key,
        s.tr(
            "Animate new connections",
            "새 연결과 요청에 움직임 표시",
            "新しい接続をアニメーションで表示",
        ),
        s.layout.motion,
        p,
        |s| s.layout.motion = !s.layout.motion,
    )
}

fn toggle(
    key: &'static str,
    title: &'static str,
    checked: bool,
    p: Palette,
    action: fn(&mut State),
) -> El {
    switch(key, title, checked, p, move |s| {
        action(s);
        s.save_layout();
    })
}

pub(crate) fn switch(
    key: &'static str,
    title: &'static str,
    checked: bool,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let track = el()
        .size(34., 20.)
        .radius(10.)
        .fill(if checked {
            p.accent
        } else {
            p.muted.alpha(0.48)
        })
        .child(
            el().size(16., 16.)
                .radius(8.)
                .fill(rune::Color::WHITE)
                .absolute(if checked { 16. } else { 2. }, 2.),
        );
    setting(p, title, track)
        .key(key)
        .role("switch")
        .checked(checked)
        .focusable(true)
        .label(title)
        .radius(6.)
        .hover(p.hover)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            action(s);
            s.finish_action(tx);
        })
}

fn flow(s: &State, p: Palette) -> El {
    let counts = controls::select(
        s,
        p,
        "select-rows",
        &s.layout.row_count.to_string(),
        [15, 30, 50, 80, 100, 200, 300]
            .into_iter()
            .map(|i| {
                (
                    format!("rows-{i}"),
                    i.to_string(),
                    Box::new(move |s: &mut State| {
                        s.layout.row_count = i;
                        s.request("rows", json!(i));
                        s.save_layout();
                    }) as Box<dyn Fn(&mut State)>,
                )
            })
            .collect(),
    );
    let display = panel(p)
        .child(toggle(
            "graph-grid-toggle",
            s.tr(
                "Show graph grid",
                "그래프 배경 격자 표시",
                "グラフの背景にグリッドを表示",
            ),
            s.layout.graph_grid,
            p,
            |s| s.layout.graph_grid = !s.layout.graph_grid,
        ))
        .child(motion_toggle(s, p, "motion-toggle"))
        .child(setting(
            p,
            s.tr("Visible rows", "표시 행 수", "表示行数"),
            counts,
        ));
    let otlp = toggle(
        "otlp-toggle",
        s.tr(
            "Receive OTLP JSON for this session",
            "이번 실행 중 OTLP JSON 수신",
            "このセッションで OTLP JSON を受信",
        ),
        s.snapshot["otlp"] == true,
        p,
        |s| s.request("otlp", json!({"enabled":s.snapshot["otlp"] != true})),
    );
    let tracing = panel(p)
        .child(otlp)
        .child(label(s.tr(
            "Match traceparent IDs in Timing. Only local, uncompressed JSON with X-BranchQuay: 1 is accepted. Disabling clears spans.",
            "타이밍 탭에서 traceparent가 일치하는 처리 구간을 봅니다. 로컬에서 X-BranchQuay: 1 헤더와 압축하지 않은 JSON을 보내세요. 끄면 수집한 구간을 삭제합니다.",
            "時間タブで traceparent が一致するスパンを表示します。X-BranchQuay: 1 ヘッダー付きのローカル非圧縮 JSON のみ対応します。無効にするとスパンを消去します。"
        ),12.,p.muted).wrap())
        .child(mono(format!("http://127.0.0.1:{}/v1/traces",crate::bridge::port()),12.,p.ink).wrap_anywhere().selectable(true));
    col()
        .gap(14.)
        .child(display)
        .child(tracing)
        .child(trailing(button(
            "reset-panels",
            s.tr(
                "Reset panel sizes",
                "패널 크기 초기화",
                "パネルサイズをリセット",
            ),
            p,
            |s| s.reset_panels(),
        )))
}

fn runtime(s: &State, p: Palette) -> El {
    let selected = s.snapshot["idle_minutes"].as_u64();
    let mut choices: Vec<controls::OptionAction> = Vec::new();
    choices.push((
        "idle-default".into(),
        s.tr("File default", "파일 기본값", "ファイルの既定値")
            .into(),
        Box::new(|s| s.request("idle", json!({"minutes":null}))),
    ));
    for minutes in [5u64, 10, 20, 30, 40, 60, 120, 240, 480, 0] {
        let title = if minutes == 0 {
            s.tr("Never", "사용 안 함", "無効").to_owned()
        } else {
            format!("{minutes} {}", s.tr("min", "분", "分"))
        };
        choices.push((
            format!("idle-{minutes}"),
            title,
            Box::new(move |s| s.request("idle", json!({"minutes":minutes}))),
        ));
    }
    let current = selected
        .map(|v| {
            if v == 0 {
                s.tr("Never", "사용 안 함", "無効").to_owned()
            } else {
                format!("{v} {}", s.tr("min", "분", "分"))
            }
        })
        .unwrap_or_else(|| {
            s.tr("File default", "파일 기본값", "ファイルの既定値")
                .into()
        });
    let options = controls::select(s, p, "select-idle", &current, choices);
    panel(p).child(setting(
        p,
        s.tr("Idle timeout", "유휴 종료 시간", "アイドル終了時間"),
        options,
    ))
}

fn services(s: &State, p: Palette) -> El {
    let data = s.services.data();
    let status = match data["docker"].as_bool() {
        Some(true) => s.tr("Docker connected", "Docker 연결됨", "Docker 接続済み"),
        Some(false) => s.tr("Docker unavailable", "Docker 사용 불가", "Docker 利用不可"),
        None => s.tr("Checking Docker…", "Docker 확인 중…", "Docker を確認中…"),
    };
    let count = data["instances"].as_array().map_or(0, |v| v.len());
    let engine = &data["engine"];
    let name = engine["name"].as_str().unwrap_or("Docker");
    let automatic = engine["automatic"] == true;
    let current = if automatic {
        s.tr("Automatic", "자동", "自動")
    } else {
        engine["name"].as_str().unwrap_or("")
    };
    let mut choices: Vec<controls::OptionAction> = vec![(
        "auto".into(),
        s.tr("Automatic", "자동", "自動").into(),
        Box::new(|s| s.request("engine/select", json!({"id":"auto"}))),
    )];
    if let Some(options) = engine["options"].as_array() {
        for option in options {
            if let (Some(id), Some(name)) = (option["id"].as_str(), option["name"].as_str()) {
                let id = id.to_owned();
                choices.push((
                    id.clone(),
                    name.to_owned(),
                    Box::new(move |s| s.request("engine/select", json!({"id":id}))),
                ));
            }
        }
    }
    let mut content = panel(p);
    if engine["options"].is_array() && !s.busy {
        content = content.child(
            setting(
                p,
                s.tr("Container engine", "컨테이너 엔진", "コンテナエンジン"),
                controls::select(s, p, "engine-select", current, choices),
            )
            .key("engine-choice"),
        );
    }
    let connection = if engine["options"].is_array() {
        format!("{name}  ·  {status}")
    } else {
        status.to_owned()
    };
    content = content.child(
        setting(
            p,
            connection,
            button(
                "engine-refresh",
                s.tr("Refresh", "새로고침", "更新"),
                p,
                State::refresh,
            ),
        )
        .key(if s.busy || !engine["options"].is_array() {
            "engine-pending"
        } else {
            "engine-status"
        }),
    );
    let hint=s.tr(
        "Engines keep separate images and volumes. Stop active Docker projects and services before switching. Review project trust again after switching.",
        "엔진마다 이미지와 볼륨을 따로 저장합니다. 전환하기 전에 Docker 프로젝트와 서비스를 중지하세요. 전환 후에는 프로젝트를 다시 신뢰해야 합니다.",
        "イメージとボリュームはエンジンごとに保存されます。変更前に Docker プロジェクトとサービスを停止し、変更後にプロジェクトの信頼を再確認してください。"
    );
    content = content.child(label(hint, 13., p.muted).wrap());
    if let (Some(cpu), Some(bytes)) = (
        engine["limits"]["cpu"].as_u64(),
        engine["limits"]["memory_bytes"].as_u64(),
    ) {
        content = content.child(
            label(
                format!("{cpu} CPU  ·  {:.1} GiB", bytes as f64 / 1073741824.),
                13.,
                p.ink,
            )
            .key("engine-limits"),
        );
        if engine["can_configure"] == true {
            content=content.child(label(s.tr(
                "Stop Colima before changing its limits. This also affects containers outside BranchQuay.",
                "할당량을 변경하려면 Colima를 먼저 중지하세요. 다른 앱에서 실행 중인 컨테이너도 중지됩니다.",
                "割り当ての変更には Colima の停止が必要です。他のアプリのコンテナも停止します。"
            ),12.,p.muted).key("engine-limits-help").wrap());
        }
    }
    if !s.busy && data["docker"] == false && engine["can_start"] == true {
        content = content.child(trailing(button(
            "engine-start",
            s.tr("Start engine", "엔진 시작", "エンジンを起動"),
            p,
            |s| s.request("engine/start", json!({})),
        )));
        if let Some(presets) = engine["presets"].as_array().filter(|p| !p.is_empty()) {
            content = content.child(
                label(
                    s.tr(
                        "Or start Colima with new CPU and memory limits",
                        "CPU와 메모리 할당량을 변경해 Colima 시작",
                        "CPU とメモリの割り当てを変更して Colima を起動",
                    ),
                    13.,
                    p.ink,
                )
                .wrap(),
            );
            let mut presets_row = control_row().gap(6.).child(rune::spacer());
            for preset in presets {
                let (Some(cpu), Some(memory)) = (preset["cpu"].as_u64(), preset["memory"].as_u64())
                else {
                    continue;
                };
                presets_row = presets_row.child(button(
                    format!("engine-start-{cpu}-{memory}"),
                    format!("{cpu} CPU / {memory} GiB"),
                    p,
                    move |s| s.request("engine/start", json!({"cpu":cpu,"memory":memory})),
                ));
            }
            content = content.child(presets_row);
        }
    }
    let count_label = match s.lang {
        crate::Language::Korean => format!("등록된 로컬 서비스 {count}개"),
        crate::Language::Japanese => format!("登録済みのローカルサービス {count} 件"),
        _ => format!("Local services  {count}"),
    };
    let local_services = panel(p)
        .child(setting(p, count_label, button(
            "open-services",
            s.tr("Open services", "서비스 열기", "サービスを開く"),
            p,
            |s| s.navigate(Page::Services),
        )))
        .child(label(s.tr(
            "Manage local databases, caches, queues and mail. Standalone services keep running after BranchQuay quits.",
            "DB, 캐시, 큐, 메일 서비스를 관리합니다. 여기서 시작한 서비스는 앱을 종료해도 계속 실행됩니다.",
            "データベース、キャッシュ、キュー、メールを管理します。単独のサービスはアプリ終了後も動作します。",
        ), 13., p.muted).wrap());
    col().gap(14.).child(content).child(local_services)
}
