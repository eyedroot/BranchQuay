pub(crate) mod controls;

use crate::{Page, State, design::*};
use rune::{El, ScrollSpec, Tx, col, el, row};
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
    let right_width = width - 216.;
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
            s.tr("Folders", "폴더", "フォルダ"),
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
    let mut rail = col()
        .w(180.)
        .h(height)
        .padding(14.)
        .gap(6.)
        .fill(p.sidebar)
        .child(bold(s.tr("Settings", "설정", "設定"), 17., p.ink));
    for ((tab, key, title), symbol) in tabs.into_iter().zip([
        "eye", "traffic", "timer", "box", "folder", "link", "check", "keyboard",
    ]) {
        rail = rail.child(
            row()
                .key(key)
                .role("button")
                .focusable(true)
                .label(title)
                .h(34.)
                .px(10.)
                .gap(9.)
                .center_y()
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
                .child(label(
                    title,
                    13.,
                    if s.settings == tab { p.accent } else { p.ink },
                ))
                .on_press(move |s: &mut State, tx: &mut Tx| {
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
        Tab::Appearance => appearance(s, p),
        Tab::Flow => flow(s, p),
        Tab::Runtime => runtime(s, p),
        Tab::Folders => crate::projects::settings(s, p, right_width),
        Tab::Services => services(s, p),
        Tab::Mcp => crate::installation::mcp(s, p),
        Tab::Status => crate::installation::view(s, p),
        Tab::Shortcuts => crate::shortcuts::view(s, p, right_width),
    };
    row().size(width, height).fill(p.card).child(rail).child(
        col()
            .w(width - 180.)
            .h(height)
            .padding(18.)
            .gap(12.)
            .child(row().center_y().child(el().grow(1.)).child(tool(
                "close-settings",
                "close",
                s.tr("Close", "닫기", "閉じる"),
                p,
                |s| s.navigate(Page::Traffic),
            )))
            .child(
                col()
                    .grow(1.)
                    .min_h(0.)
                    .scroll(ScrollSpec::default())
                    .child(body.key(format!("settings-body-{:?}", s.settings))),
            ),
    )
}

fn appearance(s: &State, p: Palette) -> El {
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
    let mut themes = col().gap(8.);
    for group in 0..2 {
        let mut cards = row().gap(7.);
        for (i, &name) in names.iter().enumerate().skip(group * 5).take(5) {
            let preview = crate::layout::Layout {
                theme: i,
                ..Default::default()
            }
            .colors(p.dark);
            let dots = row()
                .gap(5.)
                .center()
                .child(el().size(8., 8.).radius(4.).fill(preview.accent))
                .child(el().size(8., 8.).radius(4.).fill(preview.green))
                .child(el().size(8., 8.).radius(4.).fill(preview.red));
            cards = cards.child(
                col()
                    .key(format!("theme-{i}"))
                    .role("button")
                    .focusable(true)
                    .label(name)
                    .grow(1.)
                    .min_w(0.)
                    .gap(4.)
                    .center()
                    .radius(7.)
                    .padding(3.)
                    .border(
                        2.,
                        if s.layout.theme == i {
                            p.accent
                        } else {
                            rune::Color::TRANSPARENT
                        },
                    )
                    .hover(p.hover)
                    .child(
                        row()
                            .h(38.)
                            .w(75.)
                            .center()
                            .radius(6.)
                            .fill(preview.bg)
                            .border(1., preview.line)
                            .child(dots),
                    )
                    .child(label(name, 10., p.ink))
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
    let languages = row()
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
    let setting = |title: &str, control: El| {
        row()
            .center_y()
            .w_full()
            .gap(7.)
            .min_h(32.)
            .child(label(title, 13., p.ink).grow(1.).min_w(0.))
            .child(control)
    };
    let controls = col()
        .padding(10.)
        .gap(5.)
        .radius(10.)
        .fill(p.bg)
        .border(1., p.line)
        .child(setting(s.tr("Font", "글꼴", "フォント"), ui_fonts))
        .child(setting(
            s.tr("Monospaced font", "고정폭 글꼴", "等幅フォント"),
            mono_fonts,
        ))
        .child(setting(s.tr("Text size", "글자 크기", "文字サイズ"), sizes))
        .child(setting(s.tr("Language", "언어", "言語"), languages))
        .child(el().h(1.).fill(p.line))
        .child(toggle(
            "appearance-dense",
            s.tr("Compact rows", "촘촘하게 표시", "行をコンパクトに"),
            s.layout.dense,
            p,
            |s| s.layout.dense = !s.layout.dense,
        ))
        .child(toggle(
            "appearance-motion",
            s.tr(
                "Animate new connections",
                "새 연결과 요청에 움직임 표시",
                "新しい接続をアニメーションで表示",
            ),
            s.layout.motion,
            p,
            |s| s.layout.motion = !s.layout.motion,
        ));
    col()
        .gap(9.)
        .child(bold(s.tr("Appearance", "모양", "外観"), 20., p.ink))
        .child(label(s.tr("Theme", "테마", "テーマ"), 13., p.muted))
        .child(themes)
        .child(controls)
}

fn toggle(
    key: &'static str,
    title: &'static str,
    checked: bool,
    p: Palette,
    action: fn(&mut State),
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
    row()
        .key(key)
        .role("switch")
        .checked(checked)
        .focusable(true)
        .label(title)
        .h(30.)
        .w_full()
        .center_y()
        .radius(6.)
        .hover(p.hover)
        .child(label(title, 13., p.ink).grow(1.).min_w(0.))
        .child(track)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            action(s);
            s.save_layout();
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
    col()
        .gap(16.)
        .child(bold(
            s.tr("Flow & requests", "흐름과 요청", "フローとリクエスト"),
            20.,
            p.ink,
        ))
        .child(label(
            s.tr(
                "Connection and request motion",
                "연결선과 요청 움직임",
                "接続とリクエストの動き",
            ),
            13.,
            p.muted,
        ))
        .child(choice(
            "motion-toggle",
            if s.layout.motion {
                s.tr("On", "켜짐", "オン")
            } else {
                s.tr("Off", "꺼짐", "オフ")
            },
            s.layout.motion,
            p,
            |s| {
                s.layout.motion = !s.layout.motion;
                s.save_layout();
            },
        ))
        .child(label(
            s.tr("Visible rows", "표시 행 수", "表示行数"),
            13.,
            p.muted,
        ))
        .child(counts)
        .child(button(
            "reset-panels",
            s.tr(
                "Reset panel sizes",
                "패널 크기 초기화",
                "パネルサイズをリセット",
            ),
            p,
            |s| s.reset_panels(),
        ))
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
    col()
        .gap(16.)
        .child(bold(s.tr("Runtime", "실행", "実行"), 20., p.ink))
        .child(label(
            s.tr("Idle timeout", "유휴 종료 시간", "アイドル終了時間"),
            13.,
            p.muted,
        ))
        .child(options)
}

fn services(s: &State, p: Palette) -> El {
    let data = s.services.data();
    let status = match data["docker"].as_bool() {
        Some(true) => s.tr("Docker connected", "Docker 연결됨", "Docker 接続済み"),
        Some(false) => s.tr("Docker unavailable", "Docker 사용 불가", "Docker 利用不可"),
        None => s.tr("Checking Docker…", "Docker 확인 중…", "Docker を確認中…"),
    };
    let count = data["instances"].as_array().map_or(0, |v| v.len());
    col()
        .gap(16.)
        .child(bold("Docker", 20., p.ink))
        .child(label(status, 13., p.muted))
        .child(label(
            match s.lang {
                crate::Language::Korean => format!("등록된 로컬 서비스 {count}개"),
                crate::Language::Japanese => format!("登録済みのローカルサービス {count} 件"),
                _ => format!("Local services  {count}"),
            }, 13., p.ink,
        ))
        .child(label(s.tr(
            "Manage local databases, caches, queues and mail. Standalone services keep running after BranchQuay quits.",
            "DB, 캐시, 큐, 메일 서비스를 관리합니다. 여기서 시작한 서비스는 앱을 종료해도 계속 실행됩니다.",
            "データベース、キャッシュ、キュー、メールを管理します。単独のサービスはアプリ終了後も動作します。",
        ), 13., p.muted).wrap())
        .child(button(
            "open-services",
            s.tr("Open services", "서비스 열기", "サービスを開く"),
            p,
            |s| s.navigate(Page::Services),
        ))
}
