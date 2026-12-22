use super::{Projects, lookup, string};
use crate::{Page, State, design::*, settings::controls};
use rune::{El, col, spacer};
use serde_json::{Value, json};

#[derive(Clone)]
pub(super) struct Change {
    owner: String,
    previous: String,
    target: String,
}

impl Projects {
    pub(crate) fn route_applied(&mut self, selected: Option<&str>) -> bool {
        self.route_pending.take().is_some_and(|change| {
            selected == Some(&change.owner) || selected == Some(&change.previous)
        })
    }
}

fn caption(site: &Value) -> &str {
    let branch = string(site, "branch");
    if branch.is_empty() {
        string(site, "name")
    } else {
        branch
    }
}

pub(super) fn panel(s: &State, p: Palette, site: &Value) -> Option<El> {
    let owner = lookup(s, string(site, "route_source_id")).unwrap_or(site);
    let candidates = owner["route_candidates"].as_array()?;
    let id = string(owner, "id");
    let receiver = owner["route_target_id"].as_str().unwrap_or(id);
    let routed = receiver != id;
    if !routed && candidates.is_empty() {
        return None;
    }
    let current = lookup(s, receiver).filter(|_| owner["route_unavailable"] != true);
    let pending = s
        .projects
        .route_pending
        .as_ref()
        .filter(|change| change.owner == id && change.previous == receiver);
    let active = pending.map_or(receiver, |change| &change.target);
    let change_to = |target: &str| Change {
        owner: id.into(),
        previous: receiver.into(),
        target: target.into(),
    };
    let mut options: Vec<controls::OptionAction> = Vec::new();
    let mut selected = s
        .tr("Select a worktree", "워크트리 선택", "ワークツリーを選択")
        .to_owned();
    for key in std::iter::once(id).chain(candidates.iter().filter_map(Value::as_str)) {
        let Some(candidate) = lookup(s, key) else {
            continue;
        };
        let mut title = caption(candidate).to_owned();
        if key == id {
            title.push_str(s.tr(" · Original", " · 기본", " · 既定"));
        }
        if candidate["trusted"] != true {
            title.push_str(s.tr(" · Review required", " · 검토 필요", " · 要確認"));
        }
        if key == active {
            selected = title.clone();
        }
        let next = (key != receiver).then(|| change_to(key));
        options.push((
            key.into(),
            title,
            Box::new(move |s| {
                s.projects.route_pending = next.clone();
            }),
        ));
    }

    let mut heading = control_row()
        .key("route-heading")
        .gap(6.)
        .child(icon("branch", 14., if routed { p.accent } else { p.muted }))
        .child(bold(
            s.tr("Receiving worktree", "수신 워크트리", "受信ワークツリー"),
            12.5,
            p.ink,
        ))
        .child(spacer());
    if routed && pending.is_none() {
        let original = change_to(id);
        heading = heading.child(
            button(
                "route-reset",
                s.tr("Reset", "원래대로", "元に戻す"),
                p,
                move |s| {
                    s.projects.route_pending = Some(original.clone());
                },
            )
            .h(24.),
        );
    }
    let mut panel = col()
        .key("worktree-routing")
        .padding(9.)
        .gap(7.)
        .fill(p.bg)
        .border(1., if routed { p.accent.alpha(0.55) } else { p.line })
        .radius(9.)
        .child(heading)
        .child(
            mono(
                super::site_authority(owner),
                11.5,
                if routed { p.accent } else { p.muted },
            )
            .key("route-domain")
            .wrap_anywhere(),
        );
    if current.is_none() {
        panel = panel.child(
            label(
                s.tr(
                    "The selected worktree is unavailable. Choose a destination or reset.",
                    "수신 워크트리를 찾을 수 없습니다. 새 대상을 선택하거나 원래대로 돌려주세요.",
                    "受信先が見つかりません。転送先を選ぶか元に戻してください。",
                ),
                12.,
                p.red,
            )
            .key("route-unavailable")
            .wrap(),
        );
    }
    if let (Some(_), Some(current)) = (pending, current) {
        panel = panel.child(
            label(
                format!("{} · {}", s.tr("Current", "현재", "現在"), caption(current)),
                12.,
                p.muted,
            )
            .key("route-current")
            .wrap_anywhere(),
        );
    }
    panel = panel.child(controls::select(s, p, "route-target", &selected, options).w_full());
    let Some(change) = pending else {
        return Some(panel);
    };
    let Some(target) = lookup(s, &change.target) else {
        return Some(panel);
    };
    let note = if current.is_some_and(|c| c["running"] == true) {
        s.tr("All requests to this domain will switch. The current site stops once the new target is ready.",
             "이 도메인의 모든 요청을 전환합니다. 새 대상이 준비되면 기존 사이트를 중지합니다.",
             "このドメインの全リクエストを転送します。新しい転送先の準備後に現在のサイトを停止します。")
    } else {
        s.tr("All requests to this domain will use this worktree. A stopped site starts on the first request.",
             "이 도메인의 모든 요청을 전환합니다. 대상이 꺼져 있으면 첫 요청 때 실행합니다.",
             "このドメインの全リクエストを転送します。停止中のサイトは最初のリクエストで起動します。")
    };
    panel = panel
        .child(label(note, 12., p.ink).key("route-impact").wrap())
        .child(
            label(
                s.tr(
                    "The target keeps its own .env and service connections.",
                    "대상 워크트리의 .env와 서비스 연결 설정을 그대로 사용합니다.",
                    "転送先の .env とサービス接続設定をそのまま使います。",
                ),
                11.5,
                p.muted,
            )
            .key("route-env")
            .wrap(),
        );
    if s.busy {
        return Some(panel.child(
            label(s.tr("Working…", "처리 중…", "処理中…"), 12., p.accent).key("route-progress"),
        ));
    }
    let mut actions = control_row()
        .key("route-actions")
        .gap(6.)
        .child(spacer())
        .child(button(
            "route-cancel",
            s.tr("Cancel", "취소", "キャンセル"),
            p,
            |s| s.projects.route_pending = None,
        ));
    if let Some(review) = [owner, target].into_iter().find(|v| v["trusted"] != true) {
        let key = string(review, "id").to_owned();
        actions = actions.child(primary(
            "route-review",
            s.tr("Review", "신뢰 검토", "確認"),
            p,
            move |s| {
                s.review = Some(key.clone());
                s.navigate(Page::Trust);
            },
        ));
    } else {
        let change = change.clone();
        let title = if change.target == id {
            s.tr("Restore", "복원", "元に戻す")
        } else {
            s.tr("Switch", "전환", "切替")
        };
        actions = actions.child(primary("route-apply", title, p, move |s| {
            let target = (change.target != change.owner).then_some(&change.target);
            s.request(
                "worktree-route",
                json!({"id":change.owner,"target":target,"previous":change.previous}),
            );
        }));
    }
    Some(panel.child(actions))
}
