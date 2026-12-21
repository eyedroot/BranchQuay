use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::PathBuf};

use crate::{discover, Root};

pub fn preview(input: &Value) -> Result<Value> {
    let path = PathBuf::from(input["path"].as_str().context("Missing path")?);
    ensure!(path.is_absolute(), "Choose an absolute path");
    let path = path.canonicalize()?;
    ensure!(
        path.is_dir() && path.parent().is_some(),
        "Choose a project folder"
    );
    let depth = match input.get("depth") {
        None | Some(Value::Null) => {
            let home = std::env::var_os("HOME").and_then(|h| PathBuf::from(h).canonicalize().ok());
            if home.as_ref() == Some(&path) {
                0
            } else if path.join(".git").exists() || path.join("branchquay.toml").is_file() {
                2
            } else {
                3
            }
        }
        Some(value) => value.as_u64().context("Invalid depth")? as usize,
    };
    ensure!(depth <= 8, "Maximum depth is 8");
    let projects = discover::scan(&[Root {
        path: path.clone(),
        depth,
    }])?;
    let mut repositories = BTreeSet::new();
    let mut checkouts = BTreeSet::new();
    let mut apps = 0;
    let mut rows = Vec::new();
    for project in projects.iter().filter(|p| p.worker_of.is_none()) {
        if let Some(repository) = &project.repository_path {
            repositories.insert(repository);
        }
        if let Some(checkout) = &project.checkout_path {
            checkouts.insert(checkout);
        }
        apps += 1;
        if rows.len() < 100 {
            rows.push(json!({
                "name":project.name, "path":project.path, "framework":project.framework,
                "runtime":project.runtime, "runtime_image":project.runtime_image,
                "branch":project.branch, "repository_path":project.repository_path,
                "checkout_path":project.checkout_path
            }));
        }
    }
    Ok(json!({
        "path":path, "depth":depth, "projects":rows,
        "counts":{"apps":apps,"checkouts":checkouts.len(),"repositories":repositories.len()}
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previews_apps_without_workers_and_honors_depth() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("app")).unwrap();
        std::fs::write(
            dir.path().join("app/package.json"),
            r#"{"scripts":{"dev":"vite"}}"#,
        )
        .unwrap();
        let input = |depth| json!({"path":dir.path(),"depth":depth});
        assert_eq!(preview(&input(0)).unwrap()["counts"]["apps"], 0);
        let result = preview(&input(1)).unwrap();
        assert_eq!(result["counts"]["apps"], 1);
        assert_eq!(result["projects"][0]["name"], "app");
        assert!(preview(&input(9)).is_err());
    }
    #[test]
    fn preview_limits_rows_and_omits_commands() {
        let dir = tempfile::tempdir().unwrap();
        let services: String = (0..120)
            .map(|i| format!("[services.api{i}]\ncommand=['example-command']\n"))
            .collect();
        std::fs::write(dir.path().join("branchquay.toml"), services).unwrap();
        let result = preview(&json!({"path":dir.path()})).unwrap();
        assert_eq!(result["counts"]["apps"], 120);
        assert_eq!(result["projects"].as_array().unwrap().len(), 100);
        assert!(!result.to_string().contains("example-command"));
        assert!(!dir.path().join("config.json").exists());
    }
    #[test]
    fn excludes_workers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("branchquay.toml"), "[services.web]\ncommand=['echo']\n[services.jobs]\nworker_of='web'\ncommand=['echo']\n").unwrap();
        let result = preview(&json!({"path":dir.path(),"depth":0})).unwrap();
        assert_eq!(result["counts"]["apps"], 1);
        assert_eq!(result["projects"][0]["name"], "web");
    }
}
