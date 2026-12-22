use crate::{Project, State};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

pub const CONNECTION_TARGETS: &[(&str, &[&str])] = &[
    ("DB_HOST", &["postgres", "mysql", "mariadb"]),
    ("REDIS_HOST", &["redis", "valkey"]),
    ("MONGO_HOST", &["mongo"]),
    ("MONGODB_HOST", &["mongo"]),
    ("MAIL_HOST", &["mailpit"]),
];

fn valid_key(key: &str) -> bool {
    CONNECTION_TARGETS.iter().any(|(name, _)| *name == key)
}

fn supported(project: &Project) -> bool {
    project.worker_of.is_none()
        && matches!(
            project.runtime.as_str(),
            "process" | "docker" | "docker-php" | "docker-php-mix"
        )
}
impl Project {
    pub(crate) fn configure_connections(&mut self, config: &crate::Config) {
        if !supported(self) {
            return;
        }
        self.connections = config
            .connections
            .get(&self.id)
            .cloned()
            .unwrap_or_default();
        self.local_https =
            self.runtime != "process" && config.local_https.get(&self.id) == Some(&true);
        // Artisan removes inherited variables from the HTTP child when watching .env.
        if (!self.connections.is_empty() || self.local_https)
            && self.framework == "laravel"
            && self.command.get(2).is_some_and(|arg| arg == "serve")
            && std::fs::read_to_string(self.path.join(
                "vendor/laravel/framework/src/Illuminate/Foundation/Console/ServeCommand.php",
            ))
            .is_ok_and(|command| command.contains("no-reload"))
        {
            self.command.push("--no-reload".into());
        }
    }
}

impl State {
    pub(crate) fn connection_env(&self, project: &Project) -> Result<BTreeMap<String, String>> {
        let mut env = BTreeMap::new();
        if project.connections.is_empty() {
            return Ok(env);
        }
        ensure!(supported(project), "Unsupported project runtime");
        let host = if project.runtime == "process" {
            "127.0.0.1"
        } else {
            "host.docker.internal"
        };
        for (key, target) in &project.connections {
            if let Some(port) = self.resolve_connection(key, target)? {
                env.insert(key.replace("_HOST", "_PORT"), port.to_string());
            }
            env.insert(key.clone(), host.into());
        }
        Ok(env)
    }
    fn resolve_connection(&self, key: &str, target: &str) -> Result<Option<u16>> {
        ensure!(valid_key(key), "Unsupported connection key");
        if target == "host" {
            return Ok(None);
        }
        let id = target
            .strip_prefix("service:")
            .context("Invalid connection target")?;
        self.services.connection_port(id, key).map(Some)
    }

    pub(super) fn configure_connection(
        &mut self,
        id: &str,
        input: &serde_json::Value,
    ) -> Result<()> {
        let mut project = self.project(id)?;
        ensure!(supported(&project), "Unsupported project runtime");
        ensure!(
            !self.starting.contains(id)
                && self.stopping.as_deref() != Some(id)
                && self.manager.port(id).is_none(),
            "Stop this project first"
        );
        let key = input["key"].as_str().context("Invalid connection key")?;
        ensure!(valid_key(key), "Unsupported connection key");
        match input.get("target") {
            Some(serde_json::Value::Null) => {
                project.connections.remove(key);
            }
            Some(serde_json::Value::String(target)) => {
                project.connections.insert(key.into(), target.clone());
            }
            _ => anyhow::bail!("Invalid connection target"),
        }
        if let Some(target) = project.connections.get(key) {
            self.resolve_connection(key, target)?;
        }
        let mut config = self.config.clone();
        if project.connections.is_empty() {
            config.connections.remove(id);
        } else {
            config.connections.insert(id.into(), project.connections);
        }
        if config.connections != self.config.connections {
            config.trusted.remove(id);
            self.refresh(config)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn laravel_bindings_survive_development_server_spawn() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("shop");
        let vendor = root.join("vendor/laravel/framework/src/Illuminate/Foundation/Console");
        std::fs::create_dir_all(&vendor)?;
        std::fs::write(root.join("artisan"), "")?;
        std::fs::write(root.join("Dockerfile"), "FROM php:8.4-cli")?;
        std::fs::write(vendor.join("ServeCommand.php"), "option('no-reload')")?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.action("add", serde_json::json!({"path":root,"depth":0}))?;
        let id = state.projects[0].id.clone();
        let original = state.project(&id)?.command;
        assert!(!original.iter().any(|arg| arg == "--no-reload"));
        state.action(
            "connection",
            serde_json::json!({"id":id,"key":"DB_HOST","target":"host"}),
        )?;
        assert!(state
            .project(&id)?
            .command
            .iter()
            .any(|arg| arg == "--no-reload"));
        state.action(
            "connection",
            serde_json::json!({"id":id,"key":"DB_HOST","target":null}),
        )?;
        assert_eq!(state.project(&id)?.command, original);
        Ok(())
    }

    #[test]
    fn setting_connection_persists_and_revokes_trust() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("branchquay.toml"),
            "[services.web]\nruntime='process'\ncommand=['true']\nport=8000",
        )?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.action("add", serde_json::json!({"path":dir.path(), "depth":0}))?;
        let id = state.projects[0].id.clone();
        state.action("trust", serde_json::json!({"id":id}))?;
        state.action(
            "connection",
            serde_json::json!({"id":id,"key":"DB_HOST","target":"host"}),
        )?;
        assert!(!state.trusted(&state.projects[0]));
        assert_eq!(
            state.connection_env(&state.projects[0])?["DB_HOST"],
            "127.0.0.1"
        );
        assert!(!state
            .connection_env(&state.projects[0])?
            .contains_key("DB_PORT"));
        assert!(state
            .action(
                "connection",
                serde_json::json!({"id":id,"key":"DB_PASSWORD","target":"host"})
            )
            .is_err());
        assert!(state
            .action(
                "connection",
                serde_json::json!({"id":id,"key":"DB_HOST","target":"service:unknown"})
            )
            .is_err());
        let restored = State::open(dir.path().into(), 47100, None)?;
        assert_eq!(restored.projects[0].connections["DB_HOST"], "host");
        Ok(())
    }
    #[test]
    fn service_port_checks_type_and_archive() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let id = "a".repeat(40);
        let file = dir.path().join("instances.json");
        let mut record = serde_json::json!({"id":id,"name":"cache","kind":"redis","version":"7-alpine","port":16379,"web_port":null,"password":null,"archived":false});
        std::fs::write(&file, serde_json::to_vec(&vec![&record])?)?;
        let services = crate::instances::Services::new(dir.path().into());
        assert_eq!(services.connection_port(&id, "REDIS_HOST")?, 16379);
        assert!(services.connection_port(&id, "DB_HOST").is_err());
        record["archived"] = true.into();
        std::fs::write(&file, serde_json::to_vec(&vec![&record])?)?;
        assert!(services.connection_port(&id, "REDIS_HOST").is_err());
        Ok(())
    }
    #[test]
    fn accepted_keys_are_explicit() {
        assert!(valid_key("DB_HOST"));
        assert!(!valid_key("DB_PASSWORD"));
        assert!(!valid_key("OTHER_HOST"));
    }
}
