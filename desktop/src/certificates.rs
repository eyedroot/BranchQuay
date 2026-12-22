mod keychain;

use crate::{State, design::*, settings};
use branchquay::Desktop;
use rune::{AppHandle, El, el};
use time::{OffsetDateTime, UtcOffset};
use tokio::sync::mpsc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Check,
    Trust,
    Remove,
    Renew,
}

pub(crate) struct Request {
    action: Action,
    fingerprint: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Failure {
    Unavailable,
    Keychain,
    Profile,
    Temporary,
    Invalid,
    Approval,
    Unconfirmed,
    Timeout,
    Changed,
}

#[derive(Debug)]
struct Report {
    fingerprint: String,
    expires_at: i64,
    ca_expires_at: i64,
    installed: bool,
    trusted: bool,
    valid: bool,
    safe: bool,
    issue: Option<Failure>,
}

#[derive(Default)]
pub(crate) struct Manager {
    report: Option<Report>,
    confirming: Option<Action>,
    pending: Option<Action>,
    result: Option<Result<Action, Failure>>,
}

impl Manager {
    pub fn cancel_confirmation(&mut self) -> bool {
        self.confirming.take().is_some()
    }

    fn complete(&mut self, action: Action, response: Result<Report, Failure>) {
        self.pending = None;
        match response {
            Ok(report) => {
                self.result = Some(report.issue.map_or(Ok(action), Err));
                self.report = Some(report);
            }
            Err(e) => {
                self.result = Some(Err(e));
                self.report = None;
            }
        }
    }
}

pub(crate) async fn worker(
    engine: Desktop,
    app: AppHandle<State>,
    mut rx: mpsc::Receiver<Request>,
) {
    while let Some(request) = rx.recv().await {
        let action = request.action;
        let client = engine.clone();
        let certificate = tokio::task::spawn_blocking(move || {
            let info = client.certificate().map_err(|_| Failure::Unavailable)?;
            if action != Action::Check && request.fingerprint.as_ref() != Some(&info.fingerprint) {
                return Err(Failure::Changed);
            }
            if action == Action::Renew {
                client.renew_certificate().map_err(|_| Failure::Unavailable)
            } else {
                Ok(info)
            }
        })
        .await
        .unwrap_or(Err(Failure::Unavailable));
        let result = match certificate {
            Ok(info) => keychain::manage(info, action).await,
            Err(error) => Err(error),
        };
        app.update(move |s, tx| {
            s.certificates.complete(action, result);
            tx.instant();
        });
    }
}

pub(crate) fn check(s: &mut State) {
    if s.certificates.confirming.is_none() {
        start(s, Action::Check);
    }
}

fn start(s: &mut State, action: Action) {
    let m = &mut s.certificates;
    if m.pending.is_some() || action != Action::Check && m.confirming != Some(action) {
        return;
    }
    m.confirming = None;
    let Some(client) = &s.client else { return };
    let request = Request {
        action,
        fingerprint: m.report.as_ref().map(|r| r.fingerprint.clone()),
    };
    if client.certificates.try_send(request).is_err() {
        m.complete(action, Err(Failure::Unavailable));
        return;
    }
    m.pending = Some(action);
    m.result = None;
}

fn date(timestamp: i64) -> String {
    let Ok(t) = OffsetDateTime::from_unix_timestamp(timestamp) else {
        return "—".into();
    };
    let time = t.to_offset(UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC));
    format!("{} {:02}:{:02}", time.date(), time.hour(), time.minute())
}

fn message(s: &State, error: Failure) -> &'static str {
    match error {
        Failure::Unavailable => s.tr("The HTTPS certificate is unavailable.", "서버 인증서를 확인할 수 없습니다.", "サーバー証明書を確認できません。"),
        Failure::Keychain => s.tr("Cannot read the macOS login keychain.", "macOS 로그인 키체인을 확인할 수 없습니다.", "ログインキーチェーンを確認できません。"),
        Failure::Profile => s.tr("Check ownership and permissions of the profile and CA files. Keep ca.key private.", "설정 폴더와 인증서의 소유자 및 권한을 확인하세요. ca.key는 본인만 읽을 수 있어야 합니다.", "設定フォルダと認証局の権限を確認し、ca.key を非公開にしてください。"),
        Failure::Temporary => s.tr("Could not prepare the certificate check.", "인증서 검사를 준비할 수 없습니다.", "証明書の検証を準備できません。"),
        Failure::Invalid => s.tr("The certificate chain is invalid. Check the dates and renew the site certificate.", "인증서가 유효하지 않습니다. 만료일을 확인하고 서버 인증서를 갱신하세요.", "証明書が無効です。有効期限を確認し、サーバー証明書を更新してください。"),
        Failure::Approval => s.tr("The keychain change was cancelled or denied.", "키체인 변경이 취소되었거나 거부되었습니다.", "キーチェーンの変更がキャンセルされたか拒否されました。"),
        Failure::Unconfirmed => s.tr("The change could not be verified. Check again.", "키체인 변경을 확인할 수 없습니다. 다시 확인하세요.", "変更を確認できません。再確認してください。"),
        Failure::Timeout => s.tr("The keychain request timed out. Check again.", "키체인 응답 시간이 초과되었습니다. 다시 확인하세요.", "キーチェーンの応答がありません。再確認してください。"),
        Failure::Changed => s.tr("The local CA changed. Check again.", "로컬 인증 기관이 변경되었습니다. 다시 확인하세요.", "ローカル認証局が変わりました。再確認してください。"),
    }
}

fn confirm(s: &State, p: Palette, action: Action, report: &Report) -> El {
    let (hint, title) = match action {
        Action::Trust => (
            s.tr("Trust this CA for SSL in your login keychain? This applies to any site certificate it signs. Protect ca.key.",
                 "로그인 키체인에서 이 인증 기관을 SSL 용도로 신뢰할까요? 이 기관이 서명한 모든 사이트에 적용되므로 ca.key를 안전하게 보관하세요.",
                 "この認証局をログインキーチェーンで SSL 用に信頼しますか？署名したすべてのサイトに適用されます。ca.key を保護してください。"),
            s.tr("Install and trust", "설치 및 신뢰", "インストールして信頼")),
        Action::Remove => (
            s.tr("Remove this CA and its trust from your login keychain? Browser warnings may return. Profile files are kept.",
                "로그인 키체인에서 이 인증 기관과 신뢰 설정을 삭제할까요? 브라우저 경고가 다시 나타날 수 있습니다. 로컬 인증서 파일은 유지됩니다.",
                "ログインキーチェーンからこの認証局と信頼設定を削除しますか？ブラウザに警告が再表示される場合があります。ファイルは残ります。"),
            s.tr("Remove trust", "신뢰 해제 및 제거", "信頼を解除して削除")),
        Action::Renew => (
            s.tr("Issue a new certificate for all local sites? The CA and keychain stay unchanged.",
                "모든 로컬 사이트의 서버 인증서를 새로 발급할까요? 인증 기관과 키체인 설정은 유지됩니다.",
                "すべてのローカルサイトの証明書を更新しますか？認証局とキーチェーンは変更しません。"),
            s.tr("Renew", "갱신", "更新")),
        Action::Check => unreachable!(),
    };
    let mut body = rune::col().gap(8.).child(label(hint, 12.5, p.ink).wrap());
    if action != Action::Renew {
        body = body.child(
            mono(format!("SHA-256  {}", report.fingerprint), 11., p.muted)
                .wrap_anywhere()
                .selectable(true),
        );
    }
    let apply = move |s: &mut State| start(s, action);
    body.child(
        control_row()
            .gap(6.)
            .child(rune::spacer())
            .child(button(
                "certificate-cancel",
                s.tr("Cancel", "취소", "キャンセル"),
                p,
                |s| {
                    s.certificates.cancel_confirmation();
                },
            ))
            .child(if action == Action::Remove {
                danger("certificate-confirm", title, p, apply)
            } else {
                primary("certificate-confirm", title, p, apply)
            }),
    )
}

pub(crate) fn view(s: &State, p: Palette) -> El {
    let manager = &s.certificates;
    let mut header = control_row()
        .key("certificate-header")
        .gap(8.)
        .min_h(30.)
        .child(
            bold(
                s.tr("Local HTTPS", "로컬 HTTPS", "ローカル HTTPS"),
                14.,
                p.ink,
            )
            .grow(1.),
        );
    let (status, color) = if let Some(action) = manager.pending {
        match action {
            Action::Check => (s.tr("Checking…", "확인 중…", "確認中…"), p.muted),
            Action::Renew => (s.tr("Renewing…", "갱신 중…", "更新中…"), p.muted),
            _ => (
                s.tr(
                    "Waiting for macOS…",
                    "macOS 승인 대기 중…",
                    "macOS の承認待ち…",
                ),
                p.orange,
            ),
        }
    } else {
        match &manager.report {
            Some(r) if r.trusted => (s.tr("Trusted", "신뢰됨", "信頼済み"), p.green),
            Some(r) if !r.valid => (s.tr("Invalid", "유효하지 않음", "無効"), p.red),
            Some(_) => (s.tr("Not trusted", "신뢰 필요", "未信頼"), p.orange),
            None => (s.tr("Unchecked", "미확인", "未確認"), p.muted),
        }
    };
    header = header
        .child(el().size(7., 7.).radius(4.).fill(color))
        .child(label(status, 12., color).key("certificate-status"));
    if manager.pending.is_none() && manager.confirming.is_none() {
        header = header.child(tool(
            "certificate-check",
            "refresh",
            s.tr("Check certificate", "인증서 다시 확인", "証明書を再確認"),
            p,
            check,
        ));
    }
    let mut panel = settings::panel(p).key("certificate-panel").child(header);
    if let Some(Err(e)) = manager.result {
        panel = panel.child(
            label(message(s, e), 12., p.red)
                .key("certificate-error")
                .wrap(),
        );
    }
    let Some(r) = &manager.report else {
        return panel;
    };
    let expiry = date(r.expires_at);
    panel = panel.child(
        control_row()
            .key("certificate-validity")
            .gap(8.)
            .child(
                label(
                    s.tr(
                        "Site certificate expires",
                        "서버 인증서 만료",
                        "サーバー証明書の有効期限",
                    ),
                    12.,
                    p.muted,
                )
                .grow(1.)
                .min_w(0.)
                .wrap(),
            )
            .child(mono(expiry, 12., p.ink).key("certificate-expiry")),
    );
    let mut note = if r.trusted && !r.installed {
        s.tr(
            "macOS trusts this CA outside your login keychain.",
            "로그인 키체인 외부에서 신뢰하는 인증서입니다.",
            "ログインキーチェーン以外で信頼されています。",
        )
    } else if r.trusted {
        s.tr(
            "The server certificate renews automatically 7 days before expiry.",
            "서버 인증서는 만료 7일 전에 자동 갱신됩니다.",
            "サーバー証明書は有効期限の7日前に自動更新されます。",
        )
    } else {
        s.tr(
            "Install the local CA to open *.localhost sites without certificate warnings.",
            "브라우저에서 *.localhost 사이트를 경고 없이 열려면 로컬 인증 기관(CA)을 신뢰하세요.",
            "*.localhost を警告なしで開くにはローカル認証局を信頼してください。",
        )
    };
    let mut tone = p.muted;
    if !r.safe || !r.valid {
        note = message(
            s,
            if !r.safe {
                Failure::Profile
            } else {
                Failure::Invalid
            },
        );
        tone = p.orange;
    } else if let Some(Ok(action)) = manager.result {
        note = match action {
            Action::Trust if r.trusted => s.tr(
                "Trusted. Reload the site in your browser.",
                "신뢰 설정을 확인했습니다. 브라우저에서 사이트를 새로고침하세요.",
                "信頼を確認しました。ブラウザで再読み込みしてください。",
            ),
            Action::Remove if !r.installed && !r.trusted => s.tr(
                "Removed from the login keychain.",
                "로그인 키체인에서 제거했습니다.",
                "ログインキーチェーンから削除しました。",
            ),
            Action::Renew => s.tr(
                "Renewed. New HTTPS connections use the new certificate.",
                "갱신했습니다. 다음 HTTPS 연결부터 새 인증서를 사용합니다.",
                "更新しました。次の HTTPS 接続から新しい証明書を使います。",
            ),
            _ => note,
        };
    }
    if r.ca_expires_at <= OffsetDateTime::now_utc().unix_timestamp() + 30 * 86400 {
        panel = panel.child(
            label(
                format!(
                    "{}  {}",
                    s.tr("CA expiry", "인증 기관 만료", "認証局の有効期限"),
                    date(r.ca_expires_at)
                ),
                12.,
                p.orange,
            )
            .wrap(),
        );
    }
    if let Some(action) = manager.confirming {
        return panel
            .child(el().key("certificate-divider").h(1.).fill(p.line))
            .child(confirm(s, p, action, r).key("certificate-prompt"));
    }
    panel = panel.child(label(note, 12., tone).key("certificate-note").wrap());
    if manager.pending.is_some() {
        return panel;
    }
    let mut actions = control_row()
        .key("certificate-actions")
        .gap(6.)
        .child(rune::spacer());
    if r.installed {
        actions = actions.child(danger(
            "certificate-remove",
            s.tr("Remove trust…", "신뢰 해제…", "信頼を解除…"),
            p,
            |s| s.certificates.confirming = Some(Action::Remove),
        ));
    }
    if r.ca_expires_at > OffsetDateTime::now_utc().unix_timestamp() {
        actions = actions.child(button(
            "certificate-renew",
            s.tr("Renew certificate…", "인증서 갱신…", "証明書を更新…"),
            p,
            |s| s.certificates.confirming = Some(Action::Renew),
        ));
    }
    if !r.trusted && r.safe && r.valid {
        actions = actions.child(primary(
            "certificate-trust",
            s.tr(
                "Install and trust…",
                "인증서 설치 및 신뢰…",
                "インストールして信頼…",
            ),
            p,
            |s| s.certificates.confirming = Some(Action::Trust),
        ));
    }
    panel.child(actions)
}
