use crate::{Language, Page, State, design::*, projects};
use rune::{El, ScrollSpec, col, spacer};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Default)]
pub struct Import {
    pub(super) from_settings: bool,
    path: String,
    result: Option<Value>,
    error: Option<String>,
}

fn registered(result: &Value, roots: &Value) -> bool {
    roots
        .as_array()
        .is_some_and(|roots| roots.iter().any(|root| root["path"] == result["path"]))
}

pub fn begin(s: &mut State, path: String) {
    if s.busy {
        s.warning = Some(
            s.tr(
                "The local engine is busy.",
                "로컬 엔진이 작업 중입니다.",
                "ローカルエンジンが処理中です。",
            )
            .into(),
        );
        return;
    }
    let from_settings = s.page == Page::Settings || s.import.from_settings;
    s.navigate(Page::Import);
    s.import = Import {
        from_settings,
        path: path.clone(),
        ..Default::default()
    };
    s.request("preview-folder", json!({"path":path,"depth":null}));
}

pub fn receive(s: &mut State, result: Result<Value, String>) {
    if s.page != Page::Import {
        return;
    }
    match result {
        Ok(value) => {
            if let Some(path) = value["path"].as_str() {
                s.import.path = path.to_owned();
            }
            s.import.result = Some(value);
            s.import.error = None;
        }
        Err(error) => s.import.error = Some(error),
    }
}

fn detail(project: &Value, root: &str) -> String {
    let path = project["path"].as_str().unwrap_or("");
    let relative = Path::new(path)
        .strip_prefix(root)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned());
    let branch = project["branch"].as_str().filter(|v| !v.is_empty());
    let framework = project["framework"].as_str().unwrap_or("");
    let framework = match project["runtime_image"].as_str() {
        Some(image) => format!("{framework}  ·  Docker  ·  {image}"),
        None => framework.to_owned(),
    };
    match branch {
        Some(branch) => format!("{branch}  ·  {relative}  ·  {framework}"),
        None => format!("{relative}  ·  {framework}"),
    }
}

fn summary(lang: Language, counts: &Value) -> String {
    let repositories = counts["repositories"].as_u64().unwrap_or(0);
    let checkouts = counts["checkouts"].as_u64().unwrap_or(0);
    let apps = counts["apps"].as_u64().unwrap_or(0);
    match lang {
        Language::English => format!(
            "{repositories} {}   ·   {checkouts} {}   ·   {apps} {}",
            if repositories == 1 {
                "repository"
            } else {
                "repositories"
            },
            if checkouts == 1 {
                "worktree"
            } else {
                "worktrees"
            },
            if apps == 1 { "app" } else { "apps" },
        ),
        Language::Korean => {
            format!("저장소 {repositories}개   ·   작업 트리 {checkouts}개   ·   앱 {apps}개")
        }
        Language::Japanese => format!(
            "リポジトリ {repositories}件   ·   ワークツリー {checkouts}件   ·   アプリ {apps}件"
        ),
    }
}

pub fn view(s: &State, p: Palette, width: f32, height: f32) -> El {
    let result = s.import.result.as_ref();
    let duplicate = result.is_some_and(|r| registered(r, &s.snapshot["roots"]));
    let depth = result.and_then(|r| r["depth"].as_u64()).unwrap_or(0);
    let mut list = col()
        .key("import-list")
        .grow(1.)
        .min_h(0.)
        .gap(6.)
        .scroll(ScrollSpec::default());
    if let Some(error) = &s.import.error {
        list = list.child(label(error.clone(), 13., p.red));
    } else if let Some(result) = result {
        let projects = result["projects"].as_array();
        if projects.is_none_or(Vec::is_empty) {
            list = list.child(label(
                s.tr(
                    "No apps found in this folder.",
                    "이 폴더에서 앱을 찾지 못했습니다.",
                    "このフォルダにアプリが見つかりませんでした。",
                ),
                13.,
                p.muted,
            ));
        } else if let Some(projects) = projects {
            for project in projects.iter().take(100) {
                let info = detail(project, &s.import.path);
                let logo = crate::technology::project(project, 19., p.dark, 1.)
                    .unwrap_or_else(|| icon("terminal", 19., p.muted));
                list = list.child(
                    control_row().gap(10.).py(5.).child(logo).child(
                        col()
                            .gap(3.)
                            .min_w(0.)
                            .grow(1.)
                            .child(bold(project["name"].as_str().unwrap_or(""), 13., p.ink))
                            .child(label(&info, 12., p.muted).help(info)),
                    ),
                );
            }
            if result["counts"]["apps"].as_u64().unwrap_or(0) > projects.len() as u64 {
                list = list.child(label(
                    s.tr(
                        "Showing the first 100 apps.",
                        "처음 100개 앱을 표시합니다.",
                        "最初の100件を表示しています。",
                    ),
                    12.,
                    p.muted,
                ));
            }
        }
    } else {
        list = list.child(label(
            s.tr("Searching folders…", "폴더 검색 중…", "フォルダを検索中…"),
            13.,
            p.muted,
        ));
    }
    let mut body = col()
        .size(width, height)
        .gap(10.)
        .px(20.)
        .py(16.)
        .child(
            control_row()
                .child(bold(
                    s.tr("Add folder", "폴더 추가", "フォルダを追加"),
                    18.,
                    p.ink,
                ))
                .child(spacer())
                .child(tool(
                    "import-close",
                    "close",
                    s.tr("Close", "닫기", "閉じる"),
                    p,
                    State::dismiss_dialog,
                )),
        )
        .child(
            label(&s.import.path, 13., p.muted)
                .help(s.import.path.clone())
                .selectable(true),
        );
    if let Some(result) = result {
        body =
            body.child(bold(summary(s.lang, &result["counts"]), 13., p.ink).key("import-summary"));
    }
    body = body.child(list).child(label(
        s.tr(
            "Adding a folder does not trust or start its apps. Hidden and dependency folders are skipped.",
            "숨김 폴더와 의존성 폴더는 건너뜁니다. 폴더를 추가해도 앱은 실행되지 않습니다.",
            "隠しフォルダと依存関係は除外します。起動には別途承認が必要です。",
        ),
        11.,
        p.muted,
    ).key("import-scope").wrap());
    if duplicate {
        body = body.child(label(
            s.tr(
                "This folder is already registered.",
                "이미 등록된 폴더입니다.",
                "このフォルダは登録済みです。",
            ),
            12.,
            p.muted,
        ));
    }
    let mut actions = control_row().gap(7.).child(button(
        "import-choose",
        s.tr(
            "Choose another folder",
            "다른 폴더 선택",
            "別のフォルダを選択",
        ),
        p,
        |s| {
            if !s.busy {
                s.pick_folder();
            }
        },
    ));
    actions = actions.child(spacer());
    if duplicate {
        actions = actions.child(button(
            "import-settings",
            s.tr("Folder settings", "폴더 설정", "フォルダ設定"),
            p,
            |s| {
                if !s.busy {
                    let path = s.import.path.clone();
                    projects::folder(s);
                    projects::edit_folder(s, path);
                }
            },
        ));
    } else if result.is_some() && s.import.error.is_none() && !s.busy {
        if depth < 8 {
            actions = actions.child(button(
                "import-more",
                s.tr(
                    "Find more folders",
                    "하위 폴더 더 찾기",
                    "サブフォルダをさらに検索",
                ),
                p,
                move |s| {
                    if !s.busy {
                        s.import.result = None;
                        s.request(
                            "preview-folder",
                            json!({"path":s.import.path,"depth":depth + 1}),
                        );
                    }
                },
            ));
        }
        actions = actions.child(primary(
            "import-add",
            s.tr("Add folder", "폴더 추가", "フォルダを追加"),
            p,
            move |s| {
                if !s.busy {
                    s.request("add", json!({"path":s.import.path,"depth":depth}));
                }
            },
        ));
    }
    body.child(actions.key("import-actions"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_summary_distinguishes_repositories_worktrees_and_apps() {
        let counts = json!({"repositories":1,"checkouts":2,"apps":4});
        assert_eq!(
            summary(Language::English, &counts),
            "1 repository   ·   2 worktrees   ·   4 apps"
        );
        assert_eq!(
            summary(Language::Korean, &counts),
            "저장소 1개   ·   작업 트리 2개   ·   앱 4개"
        );
    }
    #[test]
    fn detects_registered_canonical_path() {
        let result = json!({"path":"/repo"});
        assert!(registered(&result, &json!([{"path":"/repo","depth":2}])));
        assert!(!registered(&result, &json!([{"path":"/other"}])));
        assert!(!registered(&result, &Value::Null));
    }
    #[test]
    fn describes_branch_and_relative_path() {
        assert_eq!(
            detail(
                &json!({"path":"/repo/web","branch":"main","framework":"vite"}),
                "/repo"
            ),
            "main  ·  web  ·  vite"
        );
        assert_eq!(
            detail(
                &json!({"path":"/outside","branch":"","framework":"node"}),
                "/repo"
            ),
            "/outside  ·  node"
        );
    }
}
