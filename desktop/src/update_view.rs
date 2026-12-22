use crate::{State, design::*, updates::Phase};
use rune::{Color, El, ScrollSpec, Tx, col, el};

pub(crate) fn status(s: &State, p: Palette) -> El {
    let message = match s.updater.phase {
        Phase::Idle => s
            .tr(
                "Updates have not been checked.",
                "업데이트를 확인하지 않았습니다.",
                "更新を確認していません。",
            )
            .to_owned(),
        Phase::Checking => s
            .tr("Checking for updates", "업데이트 확인 중", "更新を確認中")
            .to_owned(),
        Phase::Current => s
            .tr(
                "The app is up to date.",
                "최신 버전입니다.",
                "最新バージョンです。",
            )
            .to_owned(),
        Phase::Available => format!(
            "{} {}",
            s.tr("Update available", "새 버전", "新しいバージョン"),
            s.updater.version
        ),
        Phase::Downloading(100) => s
            .tr("Verifying update…", "업데이트 검증 중…", "更新を検証中…")
            .into(),
        Phase::Downloading(percent) => format!(
            "{} {percent}%",
            s.tr("Downloading", "다운로드 중", "ダウンロード中")
        ),
        Phase::Ready if !s.updater.error.is_empty() => s.updater.error.clone(),
        Phase::Ready => s
            .tr(
                "Ready to install",
                "설치 준비 완료",
                "インストールの準備完了",
            )
            .to_owned(),
        Phase::Installing => s
            .tr(
                "Installing update",
                "업데이트 설치 중",
                "更新をインストール中",
            )
            .to_owned(),
        Phase::Failed | Phase::Unavailable => s.updater.error.clone(),
    };
    label(
        message,
        12.,
        if matches!(s.updater.phase, Phase::Failed | Phase::Unavailable) {
            p.red
        } else {
            p.muted
        },
    )
    .wrap()
}

pub(crate) fn dialog(s: &State, p: Palette, w: f32, h: f32) -> El {
    let offered = !s.updater.version.is_empty();
    let width = (w - 48.).clamp(300., 540.);
    let height = (h - 48.).min(if offered { 428. } else { 238. });
    let x = (w - width) / 2.;
    let y = (h - height) / 2.;
    let title = if !offered {
        s.tr(
            "Software update",
            "소프트웨어 업데이트",
            "ソフトウェアアップデート",
        )
        .to_owned()
    } else {
        format!(
            "{} {}",
            s.tr("New version", "새 버전", "新しいバージョン"),
            s.updater.version
        )
    };
    let running = crate::projects::sites(s)
        .iter()
        .any(|site| site["running"] == true && !site["worker_of"].is_string());
    let mut body = col()
        .gap(12.)
        .child(bold(title, 19., p.ink).key("update-title"))
        .child(label(
            format!(
                "{}  {}",
                s.tr("Current version", "현재 버전", "現在のバージョン"),
                env!("CARGO_PKG_VERSION")
            ),
            12.,
            p.muted,
        ));
    if s.updater.phase != Phase::Available {
        body = body.child(status(s, p).key("update-progress"));
    }
    if let Phase::Downloading(percent) = s.updater.phase {
        body = body.child(
            el().w_full().h(4.).radius(2.).fill(p.line).child(
                el().w((width - 40.) * f32::from(percent) / 100.)
                    .h(4.)
                    .radius(2.)
                    .fill(p.accent),
            ),
        );
    }
    if !s.updater.notes.is_empty() {
        body = body.child(
            col()
                .key("update-notes")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(label(s.updater.notes.clone(), 13., p.ink).wrap_anywhere()),
        );
    } else {
        body = body.child(el().grow(1.));
    }
    if offered && running {
        body = body.child(label(s.tr(
            "Running trusted sites will restart after the update. Workers will remain stopped.",
            "업데이트 후 실행 중인 신뢰된 사이트를 다시 켭니다. 워커는 다시 켜지 않습니다.",
            "更新後、実行中の信頼済みサイトを再起動します。ワーカーは再起動しません。",
        ), 12., p.muted).wrap());
    }
    if offered {
        body = body.child(
            label(
                s.tr(
                    "Save any changes before installing. BranchQuay will restart.",
                    "설치 전에 변경 사항을 저장해 주세요. BranchQuay가 다시 시작됩니다.",
                    "インストール前に変更を保存してください。BranchQuay が再起動します。",
                ),
                12.,
                p.muted,
            )
            .wrap(),
        );
    }
    let mut actions = control_row().gap(8.).child(el().grow(1.));
    if s.updater.phase != Phase::Installing {
        actions = actions.child(button(
            "update-later",
            if offered {
                s.tr("Later", "나중에", "後で")
            } else {
                s.tr("Close", "닫기", "閉じる")
            },
            p,
            crate::updates::later,
        ));
    }
    if matches!(
        s.updater.phase,
        Phase::Available | Phase::Ready | Phase::Failed
    ) {
        actions = actions.child(primary(
            "update-install",
            match s.updater.phase {
                Phase::Failed => s.tr("Try again", "다시 확인", "再確認"),
                Phase::Ready => s.tr(
                    "Restart and install",
                    "설치 및 다시 시작",
                    "再起動してインストール",
                ),
                _ => s.tr(
                    "Download and restart",
                    "다운로드 및 다시 시작",
                    "ダウンロードして再起動",
                ),
            },
            p,
            crate::updates::install,
        ));
    }
    body = body.child(actions);
    let sheet = body
        .key("update-dialog")
        .role("dialog")
        .size(width, height)
        .px(20.)
        .py(20.)
        .fill(p.card)
        .radius(14.)
        .clip_soft(14.)
        .border(1., p.line)
        .shadow(8., 28., Color::BLACK.alpha(0.16))
        .absolute(x, y)
        .modal_tx(true, |s: &mut State, tx: &mut Tx| {
            crate::updates::later(s);
            s.finish_action(tx);
        });
    el().absolute(0., 0.)
        .size(w, h)
        .fill(Color::BLACK.alpha(0.27))
        .child(sheet)
}
