use crate::{Page, State, design::*, layout::Layout, settings};
use rune::{El, Key, KeyEvent, ScrollSpec, col, row, spacer};

fn chord(ev: &KeyEvent) -> Option<String> {
    let Key::Command(key) = ev.key else {
        return None;
    };
    if ev.mods.ctrl || ev.mods.alt || !key.is_ascii_graphic() {
        return None;
    }
    Some(format!(
        "{}⌘{}",
        if ev.mods.shift { "⇧" } else { "" },
        key.to_ascii_uppercase()
    ))
}

pub fn handle(s: &mut State, ev: &KeyEvent) -> bool {
    let key = chord(ev);
    if let Some(index) = s
        .rebinding
        .filter(|_| s.page == Page::Settings && s.settings == settings::Tab::Shortcuts)
    {
        if ev.key == Key::Escape {
            s.rebinding = None;
            return true;
        }
        let Some(key) = key else { return false };
        if matches!(
            key.as_str(),
            "⌘Q" | "⌘W"
                | "⌘H"
                | "⌘M"
                | "⌘R"
                | "⌘S"
                | "⌘F"
                | "⌘G"
                | "⇧⌘G"
                | "⇧⌘Z"
                | "⌘O"
                | "⌘C"
                | "⌘X"
                | "⌘A"
                | "⌘V"
                | "⌘Z"
                | "⌘1"
                | "⌘2"
                | "⌘3"
                | "⌘-"
                | "⌘="
                | "⌘0"
                | "⇧⌘="
        ) || s
            .layout
            .shortcuts
            .iter()
            .enumerate()
            .any(|(i, k)| i != index && k == &key)
        {
            s.error(
                s.tr(
                    "This shortcut is in use.",
                    "이미 사용 중인 단축키입니다.",
                    "使用中のショートカットです。",
                )
                .into(),
            );
            return true;
        }
        s.layout.shortcuts[index] = key;
        s.rebinding = None;
        s.warning = None;
        s.save_layout();
        return true;
    }
    let Some(key) = key else { return false };
    let Some(index) = s.layout.shortcuts.iter().position(|v| *v == key) else {
        return false;
    };
    match index {
        0 => s.toggle(Page::Jump),
        1 => s.toggle(Page::Settings),
        2 => s.toggle(Page::Usage),
        _ => s.toggle_sidebar(),
    }
    true
}

pub fn view(s: &State, p: Palette, _w: f32) -> El {
    let mut card = group(p);
    for (i, title) in [
        s.tr("Go to site", "사이트 이동", "サイトに移動"),
        s.tr("Settings", "설정", "設定"),
        s.tr("CPU and memory", "CPU와 메모리", "CPU とメモリ"),
        s.tr(
            "Toggle sidebar",
            "사이드바 접기와 펼치기",
            "サイドバーの切り替え",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let value = if s.rebinding == Some(i) {
            s.tr("Press keys…", "새 키 입력…", "キーを入力…").into()
        } else {
            s.layout.shortcuts[i].clone()
        };
        if i > 0 {
            card = card.child(rune::el().h(1.).fill(p.line));
        }
        card = card.child(
            row()
                .h(36.)
                .gap(6.)
                .center_y()
                .child(label(title, 13., p.ink))
                .child(spacer())
                .child(button(format!("bind-{i}"), value, p, move |s| {
                    s.rebinding = Some(i)
                }))
                .child(tool(
                    format!("restore-key-{i}"),
                    "reset",
                    s.tr("Reset", "되돌리기", "戻す"),
                    p,
                    move |s| {
                        let original = Layout::default().shortcuts[i].clone();
                        if let Some(other) = s.layout.shortcuts.iter().position(|k| *k == original)
                        {
                            s.layout.shortcuts.swap(i, other);
                        } else {
                            s.layout.shortcuts[i] = original;
                        }
                        s.rebinding = None;
                        s.save_layout();
                    },
                )),
        );
    }
    let mut fixed = group(p);
    for (index, (keys, title)) in [
        ("⌘+ / ⌘− / ⌘0", s.tr("Text size", "글자 크기", "文字サイズ")),
        (
            "⌘1 / ⌘2 / ⌘3",
            s.tr(
                "Sites, services, workspace",
                "사이트, 서비스, 작업 화면",
                "サイト、サービス、作業画面",
            ),
        ),
        (
            "⌘O / ⌘R",
            s.tr(
                "Choose folder / refresh",
                "폴더 선택 / 새로 고침",
                "フォルダー選択 / 更新",
            ),
        ),
        (
            "⌘F / ⌘G / ⇧⌘G",
            s.tr(
                "Find and navigate in environment editor",
                "환경 변수 찾기와 이동",
                "環境変数の検索と移動",
            ),
        ),
        (
            "⌘S",
            s.tr("Save environment file", "환경 변수 저장", "環境変数を保存"),
        ),
        (
            "⌘W / ⌘Q",
            s.tr("Close / quit", "닫기 / 종료", "閉じる / 終了"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if index > 0 {
            fixed = fixed.child(rune::el().h(1.).fill(p.line));
        }
        fixed = fixed.child(
            row()
                .h(35.)
                .center_y()
                .gap(8.)
                .child(label(title, 13., p.ink).grow(1.).min_w(0.))
                .child(mono(keys, 12., p.muted)),
        );
    }
    col()
        .w_full()
        .gap(14.)
        .scroll(ScrollSpec::default())
        .grow(1.)
        .min_h(0.)
        .child(bold(
            s.tr("Keyboard shortcuts", "단축키", "ショートカット"),
            18.,
            p.ink,
        ))
        .child(
            label(
                s.tr(
                    "Click a shortcut, then press a new Command key combination.",
                    "단축키를 누른 다음 ⌘와 함께 사용할 키를 입력하세요.",
                    "ショートカットをクリックし、⌘ と組み合わせるキーを押します。",
                ),
                12.,
                p.muted,
            )
            .wrap(),
        )
        .child(card)
        .child(bold(
            s.tr("Other shortcuts", "기본 단축키", "その他のショートカット"),
            14.,
            p.ink,
        ))
        .child(fixed)
        .child(
            label(
                s.tr(
                    "Return selects a site. ⌘Return opens its URL.",
                    "사이트 이동에서 Return으로 선택하고 ⌘Return으로 브라우저에서 엽니다.",
                    "Return で選択、⌘Return でブラウザに開きます。",
                ),
                12.,
                p.muted,
            )
            .wrap(),
        )
        .child(button(
            "reset-shortcuts",
            s.tr("Restore defaults", "기본 단축키로 복원", "デフォルトに戻す"),
            p,
            |s| {
                s.layout.shortcuts = Layout::default().shortcuts;
                s.rebinding = None;
                s.save_layout();
            },
        ))
}
