use anyhow::{Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

use crate::{Project, Root};

#[derive(Default, Deserialize)]
struct FileConfig {
    #[serde(default)]
    project: ProjectConfig,
    #[serde(default)]
    services: BTreeMap<String, ServiceConfig>,
    #[serde(default)]
    idle: IdleConfig,
}
#[derive(Default, Deserialize)]
struct IdleConfig {
    minutes: Option<u64>,
}
#[derive(Default, Deserialize)]
struct ProjectConfig {
    name: Option<String>,
}
#[derive(Default, Deserialize)]
struct ServiceConfig {
    worker_of: Option<String>,
    path: Option<PathBuf>,
    framework: Option<String>,
    project_ref: Option<String>,
    runtime: Option<String>,
    command: Option<toml::Value>,
    domain: Option<String>,
    port: Option<u16>,
    #[serde(default)]
    depends_on: Vec<String>,
}

pub fn scan(roots: &[Root]) -> Result<Vec<Project>> {
    let mut paths = HashMap::new();
    let mut checkouts = HashMap::new();
    let mut projects = Vec::new();
    for root in roots {
        walk(
            &root.path,
            root.depth,
            &mut paths,
            &mut checkouts,
            &mut projects,
        )?;
    }
    projects.sort_by(|a, b| a.path.cmp(&b.path).then(a.name.cmp(&b.name)));
    let mut counts = HashMap::new();
    for p in &projects {
        *counts.entry(p.domain.clone()).or_insert(0) += 1;
    }
    for p in &mut projects {
        if let Some((checkout, siblings)) = p
            .path
            .ancestors()
            .find_map(|dir| checkouts.get(dir).map(|trees| (dir, trees)))
        {
            let repository = siblings[0]
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            let current = checkout.file_name().unwrap_or_default().to_string_lossy();
            p.worktree_group = Some(if p.name == current {
                repository.into_owned()
            } else if p.runtime == "supabase" && p.name == format!("{current}-supabase") {
                format!("{repository} / Supabase")
            } else {
                format!("{repository} / {}", p.name)
            });
            p.linked_roots = roots
                .iter()
                .filter(|root| siblings.iter().any(|tree| tree.starts_with(&root.path)))
                .map(|root| root.path.clone())
                .collect();
        }
        if counts[&p.domain] > 1 {
            p.domain = format!("{}.{}", p.id, p.domain);
        }
    }
    Ok(projects)
}

fn walk(
    path: &Path,
    depth: usize,
    visited: &mut HashMap<PathBuf, usize>,
    checkouts: &mut HashMap<PathBuf, Arc<[PathBuf]>>,
    out: &mut Vec<Project>,
) -> Result<()> {
    let path = match fs::canonicalize(path) {
        Ok(p) if p.is_dir() => p,
        _ => return Ok(()),
    };
    if visited
        .get(&path)
        .is_some_and(|previous| *previous >= depth)
    {
        return Ok(());
    }
    let first_visit = visited.insert(path.clone(), depth).is_none();
    if first_visit && path.join(".git").exists() && !checkouts.contains_key(&path) {
        if let Ok(output) = Command::new("git")
            .arg("-C")
            .arg(&path)
            .args(["worktree", "list", "--porcelain", "-z"])
            .output()
        {
            if output.status.success() {
                let trees: Arc<[PathBuf]> = output
                    .stdout
                    .split(|byte| *byte == 0)
                    .filter_map(|field| field.strip_prefix(b"worktree "))
                    .map(|raw| PathBuf::from(std::ffi::OsStr::from_bytes(raw)))
                    .collect();
                if trees.len() > 1 {
                    for tree in trees.iter() {
                        checkouts.insert(tree.clone(), trees.clone());
                    }
                    for tree in trees.iter().filter(|tree| **tree != path) {
                        walk(tree, depth, visited, checkouts, out)?;
                    }
                }
            }
        }
    }
    if path.join("branchquay.toml").is_file() {
        if !first_visit {
            return Ok(());
        }
        let text = fs::read_to_string(path.join("branchquay.toml"))?;
        let config: FileConfig = toml::from_str(&text)
            .with_context(|| format!("invalid configuration in {}", path.display()))?;
        if !config.services.is_empty() {
            let mut local = Vec::new();
            for (key, service) in config.services {
                let name = key.clone();
                let target = path.join(service.path.unwrap_or_default());
                let target = fs::canonicalize(&target).with_context(|| {
                    format!("service path does not exist: {}", target.display())
                })?;
                if !target.starts_with(&path) {
                    anyhow::bail!("service path escapes project: {}", target.display());
                }
                let name = config
                    .project
                    .name
                    .as_ref()
                    .map(|p| format!("{p}-{name}"))
                    .unwrap_or(name);
                let mut project = new_project(
                    &target,
                    &name,
                    service.framework.as_deref().unwrap_or("custom"),
                    service.runtime.as_deref().unwrap_or("process"),
                    &[],
                );
                if let Some(reference) = service.project_ref {
                    anyhow::ensure!(
                        project.runtime == "external"
                            && !reference.is_empty()
                            && reference.len() <= 64
                            && reference
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()),
                        "Expected a Supabase project reference for an external service"
                    );
                    project.framework = "Supabase Cloud".into();
                    project.cloud_ref = Some(reference);
                }
                project.command = match service.command {
                    Some(toml::Value::String(s)) => {
                        shlex::split(&s).context("invalid command quoting")?
                    }
                    Some(toml::Value::Array(a)) => a
                        .into_iter()
                        .map(|x| {
                            x.as_str()
                                .map(str::to_owned)
                                .context("command arguments must be strings")
                        })
                        .collect::<Result<_>>()?,
                    Some(_) => anyhow::bail!("command must be a string or array"),
                    None => vec![],
                };
                project.worker_of = service.worker_of;
                if project.worker_of.is_some() {
                    anyhow::ensure!(
                        project.runtime == "process" && !project.command.is_empty(),
                        "worker requires process runtime and command"
                    );
                }
                project.port = service.port.unwrap_or(if project.runtime == "supabase" {
                    54321
                } else {
                    0
                });
                if let Some(domain) = service.domain {
                    project.domain = domain
                        .strip_suffix(".test")
                        .map(|s| format!("{s}.localhost"))
                        .unwrap_or(domain);
                }
                project.idle = config.idle.minutes.unwrap_or(20);
                project.depends_on = service.depends_on;
                local.push((key, project));
            }
            let ids: BTreeMap<_, _> = local
                .iter()
                .map(|(k, p)| (k.clone(), p.id.clone()))
                .collect();
            for (key, project) in &local {
                if let Some(owner) = &project.worker_of {
                    let parent = local
                        .iter()
                        .find(|(k, _)| k == owner)
                        .context("unknown worker owner")?;
                    anyhow::ensure!(
                        owner != key && parent.1.worker_of.is_none(),
                        "invalid worker owner"
                    );
                }
                for dependency in &project.depends_on {
                    let target = local
                        .iter()
                        .find(|(k, _)| k == dependency)
                        .context("unknown dependency")?;
                    anyhow::ensure!(
                        target.1.worker_of.is_none(),
                        "workers cannot be dependencies"
                    );
                    anyhow::ensure!(
                        project.worker_of.as_ref() != Some(dependency),
                        "worker cannot depend on its owner"
                    );
                }
            }
            for (_, mut project) in local {
                if let Some(owner) = &project.worker_of {
                    project.worker_of = Some(ids[owner].clone());
                }
                project.depends_on = project
                    .depends_on
                    .iter()
                    .map(|key| {
                        ids.get(key)
                            .cloned()
                            .with_context(|| format!("unknown dependency {key}"))
                    })
                    .collect::<Result<_>>()?;
                out.push(project);
            }
            return Ok(());
        }
    }
    if first_visit {
        if path.join("supabase/config.toml").is_file()
            || path.join("supabase/config.jsonc").is_file()
        {
            let name = format!(
                "{}-supabase",
                path.file_name().unwrap_or_default().to_string_lossy()
            );
            let mut project = new_project(&path, &name, "supabase", "supabase", &[]);
            project.port = fs::read_to_string(path.join("supabase/config.toml"))
                .ok()
                .and_then(|s| s.parse::<toml::Value>().ok())
                .and_then(|v| v.get("api")?.get("port")?.as_integer())
                .and_then(|v| u16::try_from(v).ok())
                .unwrap_or(54321);
            out.push(project);
        }
        if let Some(project) = detect(&path) {
            out.push(project);
        }
    }
    if depth == 0 {
        return Ok(());
    }
    let entries = match fs::read_dir(&path) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.')
            || matches!(
                name.as_ref(),
                "node_modules" | "vendor" | "target" | "dist" | "build" | "__pycache__" | ".venv"
            )
        {
            continue;
        }
        if entry
            .file_type()
            .map(|t| t.is_dir() && !t.is_symlink())
            .unwrap_or(false)
        {
            walk(&entry.path(), depth - 1, visited, checkouts, out)?;
        }
    }
    Ok(())
}

fn new_project(
    path: &Path,
    name: &str,
    framework: &str,
    runtime: &str,
    command: &[&str],
) -> Project {
    let hash = format!(
        "{:x}",
        Sha256::digest(format!("{}\0{}", path.display(), name).as_bytes())
    );
    let id = hash[..12].to_string();
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() {
        "project"
    } else {
        &slug[..slug.len().min(54)]
    };
    let branch = Command::new("git")
        .args(["-C"])
        .arg(path)
        .args(["branch", "--show-current"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    Project {
        id: id.clone(),
        name: name.into(),
        path: path.into(),
        framework: framework.into(),
        branch,
        cloud_ref: None,
        domain: format!("{}-{}.localhost", slug.trim_matches('-'), &id[..6]),
        runtime: runtime.into(),
        command: command.iter().map(|s| s.to_string()).collect(),
        port: if runtime == "supabase" { 54321 } else { 0 },
        idle: 20,
        depends_on: vec![],
        worker_of: None,
        worktree_group: None,
        linked_roots: Vec::new(),
    }
}

fn detect(path: &Path) -> Option<Project> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    if path.join("artisan").is_file() {
        return Some(new_project(
            path,
            &name,
            "laravel",
            "process",
            &[
                "php",
                "artisan",
                "serve",
                "--host=127.0.0.1",
                "--port={port}",
            ],
        ));
    }
    if path.join("bin/console").is_file() {
        return Some(new_project(
            path,
            &name,
            "symfony",
            "process",
            &["symfony", "server:start", "--port={port}"],
        ));
    }
    if path.join("manage.py").is_file() {
        return Some(new_project(
            path,
            &name,
            "django",
            "process",
            &[
                if path.join(".venv/bin/python").is_file() {
                    ".venv/bin/python"
                } else {
                    "python3"
                },
                "manage.py",
                "runserver",
                "127.0.0.1:{port}",
            ],
        ));
    }
    if path.join("bin/rails").is_file() {
        return Some(new_project(
            path,
            &name,
            "rails",
            "process",
            &["bin/rails", "server", "-p", "{port}"],
        ));
    }
    let package = fs::read_to_string(path.join("package.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    if let Some(p) = package {
        let deps = |key: &str| {
            p["dependencies"].get(key).is_some() || p["devDependencies"].get(key).is_some()
        };
        let framework = [
            ("next", "nextjs"),
            ("nuxt", "nuxt"),
            ("@sveltejs/kit", "sveltekit"),
            ("astro", "astro"),
            ("@angular/core", "angular"),
            ("@nestjs/core", "nestjs"),
            ("express", "express"),
            ("fastify", "fastify"),
            ("vite", "vite"),
            ("@vue/cli-service", "vue-cli"),
            ("react-scripts", "react-scripts"),
        ]
        .iter()
        .find(|(k, _)| deps(k))
        .map(|(_, v)| *v)
        .unwrap_or("node");
        let scripts = p["scripts"].as_object();
        let script = ["dev", "serve", "start"]
            .into_iter()
            .find(|s| scripts.is_some_and(|v| v.contains_key(*s)));
        if framework == "nextjs" {
            let chosen = script.and_then(|key| p["scripts"][key].as_str());
            let direct = match chosen {
                None => Some(vec!["next".to_owned(), "dev".to_owned()]),
                Some(value) if !value.chars().any(|c| ";&|$`<>\n\r".contains(c)) => {
                    shlex::split(value).filter(|args| {
                        args.first().is_some_and(|a| a == "next")
                            && args.get(1).is_some_and(|a| a == "dev")
                    })
                }
                _ => None,
            };
            if let Some(args) = direct.filter(|args| {
                chosen.is_none()
                    || args.iter().skip(2).any(|arg| {
                        ["--port", "-p", "--hostname", "-H"].contains(&arg.as_str())
                            || arg.starts_with("--port=")
                            || arg.starts_with("--hostname=")
                    })
            }) {
                let mut cleaned = vec!["node_modules/.bin/next".to_owned(), "dev".to_owned()];
                let mut index = 2;
                let mut safe = true;
                while index < args.len() {
                    let arg = &args[index];
                    if ["--port", "-p", "--hostname", "-H"].contains(&arg.as_str()) {
                        if args.get(index + 1).is_none_or(|v| v.starts_with('-')) {
                            safe = false;
                            break;
                        }
                        index += 2;
                    } else if arg.starts_with("--port=") || arg.starts_with("--hostname=") {
                        index += 1;
                    } else if (arg.starts_with("-p") || arg.starts_with("-H")) && arg.len() > 2 {
                        safe = false;
                        break;
                    } else {
                        cleaned.push(arg.clone());
                        index += 1;
                    }
                }
                if safe {
                    cleaned.extend([
                        "--hostname".into(),
                        "127.0.0.1".into(),
                        "--port".into(),
                        "{port}".into(),
                    ]);
                    let mut project = new_project(path, &name, framework, "process", &[]);
                    project.command = cleaned;
                    return Some(project);
                }
            }
        }
        if let Some(script) = script {
            let manager = if path.join("pnpm-lock.yaml").exists() {
                "pnpm"
            } else if path.join("yarn.lock").exists() {
                "yarn"
            } else if path.join("bun.lock").exists() || path.join("bun.lockb").exists() {
                "bun"
            } else {
                "npm"
            };
            let mut command = vec![manager, "run", script];
            let direct_next_script = framework == "nextjs"
                && p["scripts"][script].as_str().is_some_and(|value| {
                    !value.chars().any(|c| ";&|$`<>\n\r".contains(c))
                        && shlex::split(value).is_some_and(|args| {
                            args.first().is_some_and(|a| a == "next")
                                && args.get(1).is_some_and(|a| a == "dev")
                        })
                });
            if direct_next_script
                || matches!(
                    framework,
                    "nuxt" | "vite" | "sveltekit" | "astro" | "angular" | "vue-cli"
                )
            {
                if manager == "npm" {
                    command.push("--");
                }
                command.extend(["--port", "{port}"]);
                if matches!(
                    framework,
                    "nuxt" | "vite" | "sveltekit" | "astro" | "angular"
                ) {
                    command.extend(["--host", "127.0.0.1"]);
                } else if framework == "nextjs" {
                    command.extend(["--hostname", "127.0.0.1"]);
                }
            }
            return Some(new_project(path, &name, framework, "process", &command));
        }
    }
    if path.join("compose.yaml").is_file()
        || path.join("compose.yml").is_file()
        || path.join("docker-compose.yml").is_file()
        || path.join("docker-compose.yaml").is_file()
    {
        return Some(new_project(path, &name, "compose", "compose", &[]));
    }
    if path.join("Dockerfile").is_file() {
        let mut project = new_project(path, &name, "dockerfile", "docker", &[]);
        project.port = fs::read_to_string(path.join("Dockerfile"))
            .ok()
            .and_then(|text| {
                text.lines().find_map(|line| {
                    let mut parts = line.split_whitespace();
                    (parts.next()?.eq_ignore_ascii_case("EXPOSE"))
                        .then(|| parts.next()?.split('/').next()?.parse::<u16>().ok())
                        .flatten()
                })
            })
            .unwrap_or(0);
        return Some(project);
    }
    if path.join("Cargo.toml").is_file() {
        return Some(new_project(
            path,
            &name,
            "rust",
            "process",
            &["cargo", "run"],
        ));
    }
    if path.join("go.mod").is_file() {
        return Some(new_project(
            path,
            &name,
            "go",
            "process",
            &["go", "run", "."],
        ));
    }
    if path.join("pom.xml").is_file()
        || path.join("build.gradle").is_file()
        || path.join("build.gradle.kts").is_file()
    {
        let cmd = if path.join("pom.xml").is_file() {
            vec![
                if path.join("mvnw").is_file() {
                    "./mvnw"
                } else {
                    "mvn"
                },
                "spring-boot:run",
                "-Dspring-boot.run.arguments=--server.port={port}",
            ]
        } else {
            vec![
                if path.join("gradlew").is_file() {
                    "./gradlew"
                } else {
                    "gradle"
                },
                "bootRun",
                "--args=--server.port={port}",
            ]
        };
        return Some(new_project(path, &name, "spring", "process", &cmd));
    }
    if fs::read_dir(path).ok().is_some_and(|mut entries| {
        entries.any(|entry| {
            entry
                .ok()
                .is_some_and(|e| e.path().extension().is_some_and(|x| x == "csproj"))
        })
    }) {
        return Some(new_project(
            path,
            &name,
            "dotnet",
            "process",
            &["dotnet", "run", "--urls", "http://127.0.0.1:{port}"],
        ));
    }
    let dependencies = ["pyproject.toml", "requirements.txt"]
        .iter()
        .filter_map(|file| fs::read_to_string(path.join(file)).ok())
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    if dependencies.contains("fastapi") {
        let app = if path.join("app/main.py").is_file() {
            "app.main:app"
        } else {
            "main:app"
        };
        return Some(new_project(
            path,
            &name,
            "fastapi",
            "process",
            &["python", "-m", "uvicorn", app, "--port", "{port}"],
        ));
    }
    if dependencies.contains("flask") {
        return Some(new_project(
            path,
            &name,
            "flask",
            "process",
            &["flask", "run", "--port", "{port}"],
        ));
    }
    if path.join("index.html").is_file() {
        return Some(new_project(
            path,
            &name,
            "static",
            "process",
            &[
                "python3",
                "-m",
                "http.server",
                "{port}",
                "--bind",
                "127.0.0.1",
            ],
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn backend_markers_override_frontend_assets_and_dockerfile() {
        for (marker, framework, program) in [
            ("artisan", "laravel", "php"),
            ("bin/console", "symfony", "symfony"),
            ("manage.py", "django", "python3"),
            ("bin/rails", "rails", "bin/rails"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join(marker);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
            fs::write(dir.path().join("Dockerfile"), "FROM scratch").unwrap();
            fs::write(
                dir.path().join("package.json"),
                r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"*"}}"#,
            )
            .unwrap();
            let project = detect(dir.path()).unwrap();
            assert_eq!(project.framework, framework);
            assert_eq!(project.command[0], program);
            assert!(project.command.iter().any(|part| part.contains("{port}")));
        }
    }

    #[test]
    fn nextjs_launches_with_dynamic_port_for_package_managers() {
        for (lock, manager, extra) in [
            ("package-lock.json", "npm", true),
            ("pnpm-lock.yaml", "pnpm", false),
            ("yarn.lock", "yarn", false),
            ("bun.lock", "bun", false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join(lock), "").unwrap();
            fs::write(
                dir.path().join("package.json"),
                r#"{"scripts":{"dev":"next dev --port 3000"},"dependencies":{"next":"*"}}"#,
            )
            .unwrap();
            let project = detect(dir.path()).unwrap();
            assert_eq!(project.framework, "nextjs");
            let _ = (manager, extra);
            let expected = vec![
                "node_modules/.bin/next",
                "dev",
                "--hostname",
                "127.0.0.1",
                "--port",
                "{port}",
            ];
            assert_eq!(project.command, expected);
        }
    }

    #[test]
    fn nextjs_preserves_safe_flags_and_custom_script() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("package.json");
        fs::write(&file, r#"{"scripts":{"dev":"next dev -p 3000 --hostname=0.0.0.0 --turbo"},"dependencies":{"next":"*"}}"#).unwrap();
        assert_eq!(
            detect(dir.path()).unwrap().command,
            [
                "node_modules/.bin/next",
                "dev",
                "--turbo",
                "--hostname",
                "127.0.0.1",
                "--port",
                "{port}"
            ]
        );
        fs::write(
            &file,
            r#"{"scripts":{"dev":"prepare && next dev"},"dependencies":{"next":"*"}}"#,
        )
        .unwrap();
        assert_eq!(
            &detect(dir.path()).unwrap().command[..3],
            ["npm", "run", "dev"]
        );
        fs::write(&file, r#"{"dependencies":{"next":"*"}}"#).unwrap();
        assert_eq!(
            detect(dir.path()).unwrap().command[0],
            "node_modules/.bin/next"
        );
    }

    #[test]
    fn django_prefers_local_python_and_falls_back_to_python3() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("manage.py"), "").unwrap();
        assert_eq!(detect(dir.path()).unwrap().command[0], "python3");
        fs::create_dir_all(dir.path().join(".venv/bin")).unwrap();
        fs::write(dir.path().join(".venv/bin/python"), "").unwrap();
        assert_eq!(detect(dir.path()).unwrap().command[0], ".venv/bin/python");
    }

    #[test]
    fn discovers_duplicate_names_and_depth() {
        let dir = tempfile::tempdir().unwrap();
        for parent in ["a", "b"] {
            let p = dir.path().join(parent).join("web");
            fs::create_dir_all(&p).unwrap();
            fs::write(
                p.join("package.json"),
                r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"1"}}"#,
            )
            .unwrap();
        }
        let found = scan(&[Root {
            path: dir.path().into(),
            depth: 2,
        }])
        .unwrap();
        assert_eq!(found.len(), 2);
        assert_ne!(found[0].id, found[1].id);
        assert_ne!(found[0].domain, found[1].domain);
        assert_eq!(found[0].framework, "vite");
        assert!(scan(&[Root {
            path: dir.path().into(),
            depth: 1
        }])
        .unwrap()
        .is_empty());
    }
    #[test]
    fn worker_requires_valid_owner_and_explicit_command() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("branchquay.toml");
        let roots = [Root {
            path: dir.path().into(),
            depth: 0,
        }];
        fs::write(
            &file,
            "[services.api]\ncommand=['echo']\n[services.jobs]\nworker_of='api'\ncommand=['echo']",
        )
        .unwrap();
        let projects = scan(&roots).unwrap();
        let api = projects.iter().find(|p| p.name == "api").unwrap();
        let jobs = projects.iter().find(|p| p.name == "jobs").unwrap();
        assert_eq!(serde_json::to_value(jobs).unwrap()["worker_of"], api.id);
        assert!(serde_json::to_value(api)
            .unwrap()
            .get("worker_of")
            .is_none());
        for text in ["[services.jobs]\nworker_of='missing'\ncommand=['echo']", "[services.api]\n[services.jobs]\nworker_of='api'", "[services.api]\ndepends_on=['jobs']\n[services.jobs]\nworker_of='api'\ncommand=['echo']"] {
            fs::write(&file, text).unwrap();
            assert!(scan(&roots).is_err());
        }
    }
    #[test]
    fn reads_explicit_services() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("web")).unwrap();
        fs::write(dir.path().join("branchquay.toml"), "[services.web]\npath='web'\ncommand=['python','-m','http.server','{port}']\nport=8000\n").unwrap();
        let projects = scan(&[Root {
            path: dir.path().into(),
            depth: 2,
        }])
        .unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].command[3], "{port}");
        assert_eq!(projects[0].port, 8000);
    }
    #[test]
    fn services_resolve_dependencies_and_idle() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("branchquay.toml"), "[idle]\nminutes=7\n[services.web]\ncommand=['echo']\ndepends_on=['db']\ndomain='web.test'\n[services.db]\nruntime='external'\n").unwrap();
        let projects = scan(&[Root {
            path: dir.path().into(),
            depth: 0,
        }])
        .unwrap();
        let web = projects.iter().find(|p| p.name == "web").unwrap();
        let db = projects.iter().find(|p| p.name == "db").unwrap();
        assert_eq!(web.depends_on, vec![db.id.clone()]);
        assert_eq!(web.idle, 7);
        assert_eq!(web.domain, "web.localhost");
    }
    #[test]
    fn supabase_and_node_coexist() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("supabase")).unwrap();
        fs::write(dir.path().join("supabase/config.toml"), "[api]\nport=54331").unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"1"}}"#,
        )
        .unwrap();
        let projects = scan(&[Root {
            path: dir.path().into(),
            depth: 0,
        }])
        .unwrap();
        assert_eq!(projects.len(), 2);
        assert_eq!(
            projects
                .iter()
                .find(|p| p.runtime == "supabase")
                .unwrap()
                .port,
            54331
        );
        assert!(projects
            .iter()
            .find(|p| p.framework == "vite")
            .unwrap()
            .command
            .contains(&"{port}".to_string()));
    }
    #[test]
    fn discovers_external_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repository");
        let tree = dir.path().join("other");
        fs::create_dir(&repo).unwrap();
        let git = |args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .output()
                .unwrap()
        };
        assert!(git(&["init"]).status.success());
        fs::write(repo.join("index.html"), "hello").unwrap();
        assert!(git(&["add", "index.html"]).status.success());
        assert!(git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-m",
            "initial"
        ])
        .status
        .success());
        assert!(
            git(&["worktree", "add", "-b", "feature", tree.to_str().unwrap()])
                .status
                .success()
        );
        let repo = repo.canonicalize().unwrap();
        let tree = tree.canonicalize().unwrap();
        let profile = tempfile::tempdir().unwrap();
        let mut state = crate::State::open(profile.path().into(), 47100, None).unwrap();
        state
            .action("add", serde_json::json!({"path":repo,"depth":0}))
            .unwrap();
        let projects = state.project_list(false);
        assert_eq!(projects.len(), 2);
        let feature = projects.iter().find(|p| p["branch"] == "feature").unwrap();
        assert_eq!(feature["name"], "other");
        assert_eq!(feature["worktree_group"], "repository");
        assert_eq!(feature["linked_roots"], serde_json::json!([repo]));
        let id = &feature["id"];
        state.action("trust", serde_json::json!({"id":id})).unwrap();
        state
            .action("add", serde_json::json!({"path":tree,"depth":0}))
            .unwrap();
        let projects = state.project_list(false);
        assert_eq!(projects.len(), 2);
        assert!(projects.iter().all(|p| p["worktree_group"] == "repository"));
        assert_eq!(projects.iter().filter(|p| p["trusted"] == true).count(), 1);
        assert!(projects
            .iter()
            .any(|p| p["id"] == *id && p["trusted"] == true));
    }
    #[test]
    fn detects_supabase() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("supabase")).unwrap();
        fs::write(dir.path().join("supabase/config.toml"), "").unwrap();
        let found = scan(&[Root {
            path: dir.path().into(),
            depth: 0,
        }])
        .unwrap();
        assert_eq!(found[0].runtime, "supabase");
        assert_eq!(found[0].port, 54321);
    }
}
