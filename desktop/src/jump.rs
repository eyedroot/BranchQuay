use crate::{
    Page, State,
    design::*,
    projects::{instances, matches_query, sites, string},
};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, spacer};
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Jump {
    query: TextEdit,
    cursor: usize,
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
}
fn options(s: &State) -> Vec<Match<'_>> {
    let query = s.jump.query.text.trim().to_lowercase();
    let mut list = Vec::new();
    for (group, service) in [(sites(s), false), (instances(s), true)] {
        for item in group {
            if item["worker_of"].is_string() {
                continue;
            }
            let running = item["running"] == true || item["status"] == "running";
            if query.is_empty() {
                if !running || !item["url"].is_string() {
                    continue;
                }
            } else if !matches_query(item, &query) {
                continue;
            }
            list.push(Match {
                item,
                service,
                running,
            });
        }
    }
    list.sort_by_key(|v| !v.running);
    list
}
fn choose(s: &mut State, id: &str, open: bool) {
    let browser_url = crate::projects::lookup(s, id)
        .filter(|site| site["trusted"] == true)
        .and_then(|site| site["url"].as_str())
        .map(str::to_string);
    s.reveal(id);
    if open && let Some(url) = browser_url {
        s.open_url(&url);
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
    let entries = options(s);
    if entries.is_empty() {
        return true;
    }
    let len = entries.len();
    let current = s.jump.cursor.min(len - 1);
    let position = match ev.key {
        Key::Up => (current + len - 1) % len,
        Key::Down => (current + 1) % len,
        Key::PageUp => current.saturating_sub(8),
        Key::PageDown => (current + 8).min(len - 1),
        Key::Enter => {
            let id = entries[current].id();
            choose(s, &id, ev.mods.cmd);
            s.finish_action(tx);
            return true;
        }
        _ => return false,
    };
    tx.scroll_into_view(format!("palette-{}", entries[position].id()));
    s.jump.cursor = position;
    tx.instant();
    true
}
pub fn view(s: &State, p: Palette) -> El {
    let choices = options(s);
    let cursor = s.jump.cursor.min(choices.len().saturating_sub(1));
    let mut list = col()
        .key("jump-results")
        .gap(3.)
        .padding(7.)
        .min_h(0.)
        .grow(1.)
        .scroll(ScrollSpec::default());
    if choices.is_empty() {
        let msg = if s.jump.query.text.trim().is_empty() {
            s.tr(
                "No running sites. Type to search every site.",
                "켜진 사이트가 없습니다. 이름을 입력하면 모든 사이트에서 찾습니다.",
                "起動中のサイトはありません。入力するとすべてのサイトを検索できます。",
            )
        } else {
            s.tr(
                "No matches",
                "찾는 사이트가 없습니다.",
                "一致するサイトがありません。",
            )
        };
        list = list.child(label(msg, 13., p.muted).wrap().padding(13.));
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
            row()
                .key(format!("palette-{id}"))
                .role("button")
                .label(title.to_owned())
                .checked(selected)
                .center_y()
                .gap(9.)
                .px(11.)
                .radius(7.)
                .h(54.)
                .fill(if selected { p.accent } else { p.card })
                .on_hover(move |s: &mut State| s.jump.cursor = i)
                .on_press(move |s: &mut State, tx: &mut Tx| {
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
    col()
        .fill(p.card)
        .on_key_preview(on_key)
        .child(
            row()
                .center_y()
                .gap(10.)
                .padding(13.)
                .child(icon("search", 19., p.muted))
                .child(
                    field(
                        "palette-input",
                        &s.jump.query,
                        s.tr(
                            "Site, branch or domain",
                            "사이트, 브랜치, 도메인",
                            "サイト、ブランチ、ドメイン",
                        ),
                        p,
                        |s| {
                            s.jump.cursor = 0;
                            &mut s.jump.query
                        },
                    )
                    .grow(1.),
                )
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
            row()
                .center_y()
                .h(39.)
                .px(15.)
                .child(label(
                    s.tr(
                        "↑ ↓  Move     ↩  Select     ⌘↩  Open in browser",
                        "↑ ↓  이동     ↩  화면에서 보기     ⌘↩  브라우저로 열기",
                        "↑ ↓  移動     ↩  選択     ⌘↩  ブラウザで開く",
                    ),
                    12.,
                    p.muted,
                ))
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
        assert_eq!(options(&s).len(), 1);
        s.jump.query = TextEdit::new("Studio");
        let entries = options(&s);
        assert_eq!(entries[0].id(), "on");
        assert_eq!(entries[1].id(), "off");
        s.jump.query = TextEdit::new("topic");
        assert_eq!(options(&s)[0].id(), "off");
    }
}
