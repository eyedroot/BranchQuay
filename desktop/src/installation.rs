use crate::{State, design::*, settings};
use rune::{El, col, el};
use std::{os::unix::fs::PermissionsExt, path::Path};

pub(crate) fn check_tools(s: &mut State) {
    crate::certificates::check(s);
    let paths = std::env::var_os("PATH").unwrap_or_default();
    s.tools = [
        "git", "docker", "supabase", "node", "php", "python3", "ruby", "go", "cargo", "java",
        "dotnet",
    ]
    .into_iter()
    .map(|name| {
        let found = std::env::split_paths(&paths)
            .filter(|dir| dir.is_absolute())
            .any(|dir| {
                dir.join(name)
                    .metadata()
                    .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            });
        (name, found)
    })
    .collect();
}

pub(crate) fn view(s: &State, p: Palette) -> El {
    let mut checks = settings::panel(p);
    for (index, &(name, found)) in s.tools.iter().enumerate() {
        if index > 0 {
            checks = checks.child(el().h(1.).fill(p.line));
        }
        let used = crate::projects::sites(s).iter().any(|project| {
            let runtime = crate::projects::string(project, "runtime");
            let command = project["command"]
                .as_array()
                .and_then(|parts| parts.first())
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match name {
                "git" => true,
                "docker" => matches!(
                    runtime,
                    "docker" | "compose" | "docker-php" | "docker-php-mix" | "supabase"
                ),
                "supabase" => runtime == "supabase",
                "node" => {
                    matches!(command, "npm" | "pnpm" | "yarn" | "bun" | "node")
                        || command.starts_with("node_modules/")
                }
                "python3" => command == "python3",
                "ruby" => command == "bin/rails" || command == "ruby",
                "cargo" => command == "cargo",
                "java" => matches!(command, "mvn" | "./mvnw" | "gradle" | "./gradlew" | "java"),
                _ => runtime == "process" && command == name,
            }
        });
        let status = if found {
            s.tr("Found", "찾음", "検出")
        } else if used {
            s.tr("Needed", "설치 필요", "インストールが必要")
        } else {
            s.tr("Optional", "선택 사항", "任意")
        };
        checks = checks.child(
            control_row()
                .key(format!("check-{name}"))
                .min_h(32.)
                .gap(9.)
                .child(el().size(7., 7.).radius(4.).fill(if found {
                    p.green
                } else if used {
                    p.orange
                } else {
                    p.muted
                }))
                .child(mono(name, 13., p.ink).grow(1.))
                .child(label(
                    status,
                    12.,
                    if !found && used { p.orange } else { p.muted },
                )),
        );
    }
    col().gap(14.)
        .child(crate::certificates::view(s, p))
        .child(settings::panel(p)
            .child(settings::setting(p, s.tr("Updates", "업데이트", "アップデート"), button("update-check", s.tr("Check for updates", "업데이트 확인", "アップデートを確認"), p, crate::updates::check)))
            .child(crate::update_view::status(s, p).key("update-settings-status"))
            .child(el().h(1.).fill(p.line))
            .child(settings::setting(p, "BranchQuay", mono(env!("CARGO_PKG_VERSION"), 12., p.muted)))
            .child(el().h(1.).fill(p.line))
            .child(settings::setting(p, s.tr("Embedded engine", "내장 엔진", "内蔵エンジン"), mono(branchquay::VERSION, 12., p.muted))))
        .child(settings::setting(p, s.tr("Development tools", "개발 도구", "開発ツール"),
             button("recheck-tools", s.tr("Check again", "다시 확인", "再確認"), p, check_tools)))
        .child(label(s.tr("Tools used by detected projects are marked as needed. Install missing tools, then choose Check again. Restart the app if the PATH changed.", "감지된 프로젝트에 필요한 도구를 표시합니다. 빠진 도구를 설치하고 다시 확인하세요. PATH를 변경했다면 앱을 다시 실행하세요.", "検出されたプロジェクトに必要なツールを表示します。不足分をインストールして再確認してください。PATH を変更した場合はアプリを再起動してください。"), 13., p.muted).wrap())
        .child(checks)
}

fn connection(executable: &Path, port: u16) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "branchquay": {
                "command": executable,
                "args": ["mcp", "--port", port.to_string()]
            }
        }
    }))
    .unwrap_or_default()
}

pub(crate) fn mcp(s: &State, p: Palette) -> El {
    let port = crate::bridge::port();
    let capabilities = settings::panel(p)
        .child(
            control_row().child(mono("state", 13., p.ink).w(75.)).child(
                label(
                    s.tr(
                        "Read project paths and traffic summaries",
                        "프로젝트 경로와 요청 요약 조회",
                        "プロジェクトと通信の概要を取得",
                    ),
                    12.,
                    p.muted,
                )
                .grow(1.)
                .min_w(0.)
                .wrap(),
            ),
        )
        .child(el().h(1.).fill(p.line))
        .child(
            control_row().child(mono("start", 13., p.ink).w(75.)).child(
                label(
                    s.tr(
                        "Start trusted projects",
                        "신뢰한 프로젝트 시작",
                        "信頼済みプロジェクトを起動",
                    ),
                    12.,
                    p.muted,
                )
                .grow(1.)
                .min_w(0.)
                .wrap(),
            ),
        )
        .child(el().h(1.).fill(p.line))
        .child(
            control_row().child(mono("stop", 13., p.ink).w(75.)).child(
                label(
                    s.tr("Stop projects", "프로젝트 중지", "プロジェクトを停止"),
                    12.,
                    p.muted,
                )
                .grow(1.)
                .min_w(0.)
                .wrap(),
            ),
        );
    let mut content = col()
        .gap(14.)
        .child(label(format!("127.0.0.1:{port}"), 12., p.muted).selectable(true))
        .child(capabilities)
        .child(label(s.tr(
            "Keep BranchQuay running. A connected client can read project paths and traffic summaries, start trusted projects and stop projects.",
            "BranchQuay를 실행한 상태에서 연결하세요. 연결한 도구는 프로젝트 경로와 요청 요약을 읽고, 신뢰한 프로젝트를 시작하거나 실행 중인 프로젝트를 중지할 수 있습니다.",
            "BranchQuay を起動したまま接続してください。クライアントはプロジェクトのパスと通信の概要を読み取り、信頼済みプロジェクトの起動や停止ができます。",
        ), 13., p.muted).wrap());
    let Some(path) = std::env::current_exe()
        .ok()
        .filter(|path| path.to_str().is_some())
    else {
        return content.child(label(
            s.tr(
                "Unable to resolve the app path.",
                "앱 경로를 확인할 수 없습니다.",
                "アプリのパスを確認できません。",
            ),
            13.,
            p.red,
        ));
    };
    let config = connection(&path, crate::bridge::port());
    let caption = if s.copied_until.is_some() {
        s.tr("Copied", "복사됨", "コピー済み")
    } else {
        s.tr("Copy JSON", "JSON 복사", "JSON をコピー")
    };
    let code = mono(&config, 12.5, p.ink).wrap_anywhere().selectable(true);
    let client = settings::panel(p)
        .child(settings::setting(
            p,
            s.tr(
                "Client configuration",
                "클라이언트 설정",
                "クライアント設定",
            ),
            button("copy-mcp", caption, p, move |s| s.copy(&config)),
        ))
        .child(el().h(1.).fill(p.line))
        .child(code);
    content = content.child(client)
        .child(label(s.tr(
            "Merge this entry into a client that uses mcpServers. Copy it again if you move the app or change ports.",
            "mcpServers 형식을 쓰는 클라이언트의 기존 설정에 이 항목을 추가하세요. 앱을 옮기거나 포트를 바꾸면 다시 복사하세요.",
            "mcpServers 形式の設定にこの項目を追加してください。アプリの場所やポートを変更した場合はもう一度コピーしてください。",
        ), 12., p.muted).wrap());
    content
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mcp_uses_the_actual_bundle_and_server_port() {
        let path = Path::new("/Applications/Local App.app/Contents/MacOS/Local App");
        let value: serde_json::Value = serde_json::from_str(&connection(path, 49120)).unwrap();
        let server = &value["mcpServers"]["branchquay"];
        assert_eq!(server["command"], path.to_str().unwrap());
        assert_eq!(
            server["args"],
            serde_json::json!(["mcp", "--port", "49120"])
        );
    }
}
