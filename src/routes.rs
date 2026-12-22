use crate::{Project, State};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;

pub(super) fn group_candidates(projects: &mut [Project]) {
    let mut groups = HashMap::<_, Vec<usize>>::new();
    for (i, p) in projects.iter().enumerate() {
        if p.worker_of.is_some()
            || !matches!(
                p.runtime.as_str(),
                "process" | "docker" | "docker-php" | "docker-php-mix" | "compose"
            )
        {
            continue;
        }
        let (Some(repository), Some(checkout)) = (&p.repository_path, &p.checkout_path) else {
            continue;
        };
        let Ok(relative) = p.path.strip_prefix(checkout) else {
            continue;
        };
        // A monorepo can contain multiple apps, and one app directory can declare several services.
        groups
            .entry((repository, relative, &p.service_key))
            .or_default()
            .push(i);
    }
    let groups: Vec<_> = groups
        .into_values()
        .filter(|group| group.len() > 1)
        .collect();
    for group in groups {
        for &i in &group {
            projects[i].route_candidates = group
                .iter()
                .filter(|&&j| projects[j].checkout_path != projects[i].checkout_path)
                .map(|&j| projects[j].id.clone())
                .collect();
        }
    }
}

impl State {
    pub(super) fn receiver<'a>(&'a self, owner: &'a str) -> &'a str {
        self.config
            .worktree_routes
            .get(owner)
            .map_or(owner, String::as_str)
    }

    fn source_for(&self, target: &str) -> Option<&str> {
        self.config
            .worktree_routes
            .iter()
            .find(|(_, id)| id.as_str() == target)
            .map(|(id, _)| id.as_str())
    }

    fn route_available(&self, owner: &str, target: &str) -> bool {
        !self.config.worktree_routes.contains_key(target)
            && self.source_for(target).is_none_or(|source| source == owner)
    }

    pub(super) fn describe_route(&self, p: &Project, item: &mut Value) {
        if let Some(source) = self.source_for(&p.id) {
            if p.route_candidates.iter().any(|id| id == source) {
                item["route_source_id"] = json!(source);
            }
        } else if !p.route_candidates.is_empty() || self.config.worktree_routes.contains_key(&p.id)
        {
            item["route_candidates"] = json!(p
                .route_candidates
                .iter()
                .filter(|id| self.route_available(&p.id, id))
                .collect::<Vec<_>>());
            if let Some(target) = self.config.worktree_routes.get(&p.id) {
                item["route_target_id"] = json!(target);
                if !p.route_candidates.contains(target) {
                    item["route_unavailable"] = json!(true);
                }
            }
        }
    }

    pub(super) fn check_receiver(&self, owner: &str, target: &str) -> Result<()> {
        ensure!(
            self.receiver(owner) == target,
            "The receiving worktree changed. Retry the request."
        );
        if owner != target {
            let site = self.project(owner)?;
            ensure!(
                self.trusted(&site),
                "Review and trust the original site first"
            );
            ensure!(
                site.route_candidates.iter().any(|id| id == target)
                    && self.route_available(owner, target),
                "The receiving worktree is unavailable. Select a worktree or restore the original."
            );
        }
        Ok(())
    }

    pub(super) fn check_switch(
        &mut self,
        owner: &str,
        previous: &str,
        target: &str,
    ) -> Result<bool> {
        let site = self.project(owner)?;
        ensure!(
            self.receiver(owner) == previous,
            "Receiving worktree changed. Check the current selection."
        );
        ensure!(
            self.source_for(owner).is_none(),
            "This worktree already receives another domain"
        );
        ensure!(previous != target, "This worktree is already selected");
        if target != owner {
            ensure!(
                site.route_candidates.iter().any(|id| id == target),
                "Select the same service in another worktree"
            );
            ensure!(
                self.route_available(owner, target),
                "That worktree already has an active route"
            );
        }
        let previous_is_site =
            previous == owner || site.route_candidates.iter().any(|id| id == previous);
        ensure!(
            !previous_is_site || !self.busy(previous),
            "Stop dependent services first"
        );
        ensure!(
            self.trusted(&site),
            "Review and trust the original site first"
        );
        let plan = self.plan(target)?;
        for p in &plan {
            ensure!(self.trusted(p), "Review and trust {} first", p.name);
            ensure!(
                p.id != previous,
                "The selected worktree depends on the current receiver"
            );
        }
        Ok(previous_is_site && self.manager.port(previous).is_some())
    }

    pub(super) fn save_route(&mut self, owner: &str, target: &str) -> Result<()> {
        let mut config = self.config.clone();
        if target == owner {
            config.worktree_routes.remove(owner);
        } else {
            config
                .worktree_routes
                .insert(owner.to_string(), target.to_string());
        }
        self.save(config)
            .context("Could not save the receiving worktree")?;
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
        Ok(())
    }
}
