use crate::{Page, State, design::*, layout::Layout, settings};
use rune::{El, Key, KeyEvent, ScrollSpec, col, spacer};

// macOS may deliver a command letter in the current input source (e.g. ㅏ for K).
pub fn physical_command(
    ev: &KeyEvent,
    physical: Option<rune::PhysicalKeyCode>,
) -> Option<KeyEvent> {
    if !matches!(ev.key, Key::Command(c) if !c.is_ascii())
        || !ev.mods.cmd
        || ev.mods.alt
        || ev.mods.ctrl
    {
        return None;
    }
    let shortcut = rune::Shortcut::from_physical_key(physical?, ev.mods).ok()?;
    let name = shortcut.key_name();
    let c = name.chars().next()?;
    (name.len() == 1 && c.is_ascii_alphabetic()).then_some(KeyEvent {
        key: Key::Command(c.to_ascii_lowercase()),
        mods: ev.mods,
    })
}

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
        0 => s.open_palette(),
        1 => s.toggle(Page::Settings),
        2 => s.toggle(Page::Usage),
        _ => s.toggle_sidebar(),
    }
    true
}

pub fn view(s: &State, p: Palette, _w: f32) -> El {
    let mut card = group(p);
    for (i, title) in [
        s.tr("Quick search", "빠른 검색", "クイック検索"),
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
            control_row()
                .h(36.)
                .gap(6.)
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
                "Traffic, requests, logs",
                "트래픽, 요청, 로그",
                "フロー、リクエスト、ログ",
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
                "Find requests or environment variables",
                "요청 또는 환경 변수 검색",
                "リクエストまたは環境変数を検索",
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
            control_row()
                .h(35.)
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
                    "Return selects a site. ⌘Return opens a trusted URL. Type > to see commands.",
                    "빠른 검색에서 Return으로 사이트를 선택하고 ⌘Return으로 신뢰한 사이트를 엽니다. >를 입력하면 명령이 표시됩니다.",
                    "Return で選択、⌘Return で信頼済みサイトを開きます。> でコマンドを表示します。",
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

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn command(c: char) -> KeyEvent {
        KeyEvent {
            key: Key::Command(c),
            mods: Mods {
                cmd: true,
                ..Default::default()
            },
        }
    }

    #[test]
    fn default_shortcuts_open_search_and_respect_custom_bindings() {
        let mut s = State::default();
        assert!(handle(&mut s, &command('k')));
        assert_eq!(s.page, Page::Jump);
        assert_eq!(s.next_focus, Some("palette-input"));
        s.navigate(Page::Traffic);
        s.layout.shortcuts[0] = "⌘J".into();
        assert!(!handle(&mut s, &command('k')));
        assert!(handle(&mut s, &command('j')));
        assert_eq!(s.page, Page::Jump);
        assert!(handle(&mut s, &command('b')));
        assert!(s.layout.collapsed);
        let mut with_option = command('j');
        with_option.mods.alt = true;
        assert!(!handle(&mut s, &with_option));
    }
}
