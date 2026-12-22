use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "update-resume.json";
const EXPIRY: u64 = 30 * 60;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Site {
    id: String,
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Resume {
    version: String,
    created: u64,
    sites: Vec<Site>,
}

fn now() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|v| v.as_secs())
        .map_err(|e| e.to_string())
}

fn eligible(project: &Value) -> Option<Site> {
    if project["running"] != true
        || project["trusted"] != true
        || project["worker_of"].is_string()
        || project["starting"] == true
        || project["stopping"] == true
    {
        return None;
    }
    let id = project["id"].as_str()?.to_owned();
    let path = PathBuf::from(project["path"].as_str()?);
    (!id.is_empty() && path.is_absolute()).then_some(Site { id, path })
}

pub(crate) fn save(snapshot: &Value, version: &str) -> Result<(), String> {
    let dir = branchquay::home().map_err(|e| e.to_string())?;
    let projects = snapshot["projects"]
        .as_array()
        .ok_or("Project state unavailable")?;
    if projects
        .iter()
        .any(|p| p["starting"] == true || p["stopping"] == true)
    {
        return Err("Wait for site startup or shutdown to finish before updating.".into());
    }
    let sites = projects.iter().filter_map(eligible).collect();
    let resume = Resume {
        version: version.to_owned(),
        created: now()?,
        sites,
    };
    let mut file = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut file, &resume).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist(dir.join(FILE)).map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn clear() {
    if let Ok(dir) = branchquay::home() {
        let _ = std::fs::remove_file(dir.join(FILE));
    }
}

fn consume(dir: &Path, version: &str, time: u64) -> Result<Vec<Site>, String> {
    let path = dir.join(FILE);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    std::fs::remove_file(path).map_err(|e| e.to_string())?;
    let resume: Resume = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if resume.version != version || time < resume.created || time - resume.created > EXPIRY {
        return Ok(Vec::new());
    }
    Ok(resume.sites)
}

pub(crate) fn start(engine: branchquay::Desktop, app: rune::AppHandle<crate::State>) {
    std::thread::spawn(move || {
        let result = (|| -> Result<(), String> {
            let dir = branchquay::home().map_err(|e| e.to_string())?;
            let sites = consume(&dir, env!("CARGO_PKG_VERSION"), now()?)?;
            let mut failed = Vec::new();
            for site in sites {
                let snapshot = engine.overview();
                let allowed = snapshot["projects"].as_array().is_some_and(|projects| {
                    projects.iter().any(|p| {
                        p["id"].as_str() == Some(&site.id)
                            && p["path"].as_str().map(Path::new) == Some(site.path.as_path())
                            && p["trusted"] == true
                            && !p["worker_of"].is_string()
                    })
                });
                if !allowed || engine.request("start", json!({"id":site.id})).is_err() {
                    failed.push(site.id);
                }
            }
            if !failed.is_empty() {
                return Err(format!(
                    "Could not restore these projects after updating: {}",
                    failed.join(", ")
                ));
            }
            Ok(())
        })();
        if let Err(error) = result {
            app.update(move |state, tx| {
                state.error(error);
                tx.instant();
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn running_trusted_sites_only() {
        let site = json!({"id":"web","path":"/work/web","running":true,"trusted":true});
        assert!(eligible(&site).is_some());
        for field in [
            json!({"worker_of":"web"}),
            json!({"trusted":false}),
            json!({"running":false}),
            json!({"starting":true}),
        ] {
            let mut p = site.clone();
            p.as_object_mut()
                .unwrap()
                .extend(field.as_object().unwrap().clone());
            assert!(eligible(&p).is_none());
        }
    }
    #[test]
    fn resume_is_one_shot_and_rejects_stale_version_and_invalid_data() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join(FILE);
        let r = Resume {
            version: "2".into(),
            created: 100,
            sites: vec![Site {
                id: "web".into(),
                path: "/web".into(),
            }],
        };
        std::fs::write(&path, serde_json::to_vec(&r).unwrap()).unwrap();
        assert_eq!(consume(d.path(), "2", 101).unwrap().len(), 1);
        assert!(consume(d.path(), "2", 101).unwrap().is_empty());
        for (version, time) in [("1", 101), ("2", 99), ("2", 100 + EXPIRY + 1)] {
            std::fs::write(&path, serde_json::to_vec(&r).unwrap()).unwrap();
            assert!(consume(d.path(), version, time).unwrap().is_empty());
        }
        std::fs::write(&path, b"bad").unwrap();
        assert!(consume(d.path(), "2", 101).is_err());
        assert!(!path.exists());
    }
}
