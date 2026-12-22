use crate::Project;
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn version(value: &str) -> Option<String> {
    let input = value.trim().trim_start_matches('v');
    let parts: Vec<_> = input.split('.').collect();
    (parts.len() <= 3
        && parts.iter().all(|v| {
            !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) && v.parse::<u32>().is_ok()
        }))
    .then(|| input.to_owned())
}

pub(crate) fn is_node(p: &Project) -> bool {
    p.runtime == "process"
        && p.command.first().is_some_and(|prog| {
            matches!(prog.as_str(), "npm" | "pnpm" | "node" | "yarn")
                || prog.starts_with("node_modules/")
        })
}

pub(crate) fn requested(p: &Project) -> Option<String> {
    if !is_node(p) {
        return None;
    }
    for dir in p.path.ancestors() {
        let package = fs::read(dir.join("package.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        if let Some(manifest) = &package {
            let runtime = &manifest["devEngines"]["runtime"];
            if runtime["name"] == "node" {
                if let Some(v) = runtime["version"].as_str().and_then(version) {
                    return Some(v);
                }
            }
            if let Some(v) = manifest["volta"]["node"].as_str().and_then(version) {
                return Some(v);
            }
        }
        for marker in [".node-version", ".nvmrc"] {
            if let Some(v) = fs::read_to_string(dir.join(marker))
                .ok()
                .as_deref()
                .and_then(version)
            {
                return Some(v);
            }
        }
        if dir.join(".git").exists()
            || dir.join("pnpm-workspace.yaml").is_file()
            || package.is_some_and(|j| j.get("workspaces").is_some())
        {
            break;
        }
    }
    None
}

fn matches_version(actual: &str, wanted: &str) -> bool {
    actual == wanted
        || actual
            .strip_prefix(wanted)
            .is_some_and(|s| s.starts_with('.'))
}

fn installed(wanted: &str) -> Option<PathBuf> {
    let home = PathBuf::from(env::var_os("HOME")?);
    let mise = env::var_os("MISE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share/mise"));
    let nvm = env::var_os("NVM_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".nvm"));
    for root in [mise.join("installs/node"), nvm.join("versions/node")] {
        if let Some((_, bin)) = fs::read_dir(&root)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let actual = version(entry.file_name().to_str()?)?;
                let bin = entry.path().join("bin");
                if !matches_version(&actual, wanted) || !bin.join("node").is_file() {
                    return None;
                }
                let key: Vec<_> = actual
                    .split('.')
                    .filter_map(|s| s.parse::<u32>().ok())
                    .collect();
                Some((key, bin))
            })
            .max_by(|(a, _), (b, _)| a.cmp(b))
        {
            return Some(bin);
        }
    }
    None
}

fn next_node_options(existing: Option<&str>) -> String {
    match existing.filter(|value| !value.is_empty()) {
        Some(value) => format!("{value} --dns-result-order=ipv4first"),
        None => "--dns-result-order=ipv4first".into(),
    }
}

pub(crate) fn configure(
    p: &Project,
    cmd: &mut Command,
    ca: Option<&Path>,
    url: &str,
    directory: &Path,
) -> Result<()> {
    if !is_node(p) {
        return Ok(());
    }
    check_dependencies(p)?;
    if let Some(wanted) = p.node_version.as_deref() {
        if let Some(bin) = installed(wanted) {
            let path = env::var_os("PATH").unwrap_or_default();
            cmd.env(
                "PATH",
                env::join_paths(std::iter::once(bin).chain(env::split_paths(&path)))?,
            );
        } else {
            let actual = Command::new("node")
                .arg("--version")
                .output()
                .ok()
                .filter(|v| v.status.success())
                .and_then(|out| version(&String::from_utf8_lossy(&out.stdout)));
            ensure!(
                actual
                    .as_deref()
                    .is_some_and(|v| matches_version(v, wanted)),
                "Node {wanted} is required. Install it with mise or nvm, or put it on PATH."
            );
        }
    }
    if let Some(ca) = ca.filter(|_| env::var_os("NODE_EXTRA_CA_CERTS").is_none()) {
        cmd.env("NODE_EXTRA_CA_CERTS", ca);
    }
    if p.framework == "nextjs" {
        cmd.env("ALLOWED_DEV_ORIGINS", &p.domain);
        let hook = directory.join("next-fetch.cjs");
        fs::write(&hook, include_bytes!("next_fetch.cjs"))?;
        let options = next_node_options(env::var("NODE_OPTIONS").ok().as_deref());
        cmd.env("BRANCHQUAY_SITE_ID", &p.id)
            .env("BRANCHQUAY_SITE_URL", url)
            .env(
                "NODE_OPTIONS",
                format!("{options} --require={}", serde_json::to_string(&hook)?),
            );
    }
    Ok(())
}

fn check_dependencies(p: &Project) -> Result<()> {
    let program = &p.command[0];
    let Ok(bytes) = fs::read(p.path.join("package.json")) else {
        return Ok(());
    };
    let package: serde_json::Value =
        serde_json::from_slice(&bytes).context("Invalid package.json")?;
    let install = crate::discover::package_manager(&p.path);
    let modules = p.path.join("node_modules");
    if let Some(deps) = package["dependencies"].as_object() {
        for name in deps.keys() {
            if name.split('/').any(|part| matches!(part, "" | "." | "..")) {
                continue;
            }
            let link = modules.join(name);
            if link.is_symlink()
                && !link.join("package.json").is_file()
                && !link.join("index.js").is_file()
            {
                anyhow::bail!("Broken dependency link for {name}. Run {install} install at the workspace root before starting {}.",p.name)
            }
        }
    }
    if program.starts_with("node_modules/") && !p.path.join(program).is_file() {
        anyhow::bail!("Missing {program}. Run {install} install at the workspace root.")
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn next_dns_option_preserves_other_options() {
        assert_eq!(
            next_node_options(Some("--trace-warnings")),
            "--trace-warnings --dns-result-order=ipv4first"
        );
        assert_eq!(next_node_options(None), "--dns-result-order=ipv4first");
    }
    #[test]
    fn version_pins_are_numeric_and_match_whole_components() {
        for invalid in ["", "lts/*", "../../node", "22.*", "2.0.0.0", ">=20", "1.a"] {
            assert!(version(invalid).is_none());
        }
        assert_eq!(version("v20.13.0\n").as_deref(), Some("20.13.0"));
        assert!(!matches_version("22.12.10", "22.1"));
        assert!(matches_version("22.12.10", "22.12"));
    }
    #[test]
    fn local_pin_precedes_workspace_and_stops_at_git_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let app = root.join("web");
        fs::create_dir(&app).unwrap();
        fs::write(root.join(".node-version"), "18").unwrap();
        let project = Project {
            path: app.clone(),
            runtime: "process".into(),
            command: vec!["npm".into()],
            ..Default::default()
        };
        assert_eq!(requested(&project).as_deref(), Some("18"));
        fs::create_dir(app.join(".git")).unwrap();
        assert!(requested(&project).is_none());
        fs::write(app.join(".nvmrc"), "v22").unwrap();
        assert_eq!(requested(&project).as_deref(), Some("22"));
    }
}
