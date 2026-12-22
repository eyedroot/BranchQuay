use base64::{Engine, engine::general_purpose::STANDARD};
use rune_update::{
    apply::{MacosApplyArgs, parse_macos_apply_argv},
    config::UpdaterConfig,
    engine::UpdateEngine,
    feed::{CheckCtx, Feed, FeedCandidate, FeedOutcome, GitHubReleasesFeed, compare_semver},
    hooks::DefaultHooks,
    machine::Target,
    macos::{self, MacPlatform, MacUpdateConfig, receipt},
    model::{DeliveryMode, PayloadFormat, UpdateError},
    platform::{Platform, Report},
    store::FileUpdateStore,
    transport::UreqTransport,
    trust::{MacCertificate, MacTeamPolicy, SignatureMode},
};
use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

pub(crate) const BUNDLE_ID: &str = "io.github.eyedroot.branchquay";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const TARGET: &str = "darwin-aarch64";
const EXECUTABLE: &str = "Contents/MacOS/BranchQuay";

fn updates_dir() -> Result<PathBuf, String> {
    let dir = branchquay::home()
        .map_err(|e| e.to_string())?
        .join("updates");
    receipt::ensure_private_dir(&dir)?;
    dir.canonicalize().map_err(|e| e.to_string())
}

fn team_policy(team: String) -> MacTeamPolicy {
    MacTeamPolicy::WithCertificate {
        teams: vec![team],
        certificate: MacCertificate::DeveloperId,
    }
}

fn newer_release(version: &str, current: &str) -> bool {
    version.split('.').count() == 3
        && version
            .split('.')
            .all(|part| part.parse::<u32>().is_ok_and(|n| n.to_string() == part))
        && compare_semver(version, current) == Some(Ordering::Greater)
}

fn validate_offer(candidate: &FeedCandidate, current: &str) -> Result<(), UpdateError> {
    let offer = &candidate.offer;
    let v = &offer.version;
    // The signature covers the payload digest but not its URL. Pin the repository and tag too.
    let url = format!(
        "https://github.com/eyedroot/BranchQuay/releases/download/v{v}/BranchQuay_{v}_aarch64.zip"
    );
    if candidate.app != "branchquay"
        || candidate.artifact != "desktop"
        || candidate.channel != "stable"
        || candidate.target_key != TARGET
        || candidate.fallback.is_some()
        || !newer_release(v, current)
        || offer.delivery != DeliveryMode::InAppRestart
        || !offer.sequence.is_some_and(|seq| seq > 0)
        || !offer.payload.as_ref().is_some_and(|p| {
            p.url == url && p.format == PayloadFormat::Zip && p.deltas.is_empty() && p.size > 0
        })
    {
        return Err(UpdateError::verification(
            "Unexpected BranchQuay release metadata",
        ));
    }
    Ok(())
}

struct ReleaseFeed {
    github: GitHubReleasesFeed,
    notes: Mutex<String>,
}

impl ReleaseFeed {
    fn new() -> Self {
        Self {
            github: GitHubReleasesFeed::latest_download("eyedroot", "BranchQuay"),
            notes: Mutex::default(),
        }
    }
}

impl Feed for ReleaseFeed {
    fn id(&self) -> &str {
        self.github.id()
    }

    fn check(&self, ctx: &CheckCtx<'_>) -> Result<FeedOutcome, UpdateError> {
        let result = self.github.check(ctx)?;
        if let FeedOutcome::Available(candidate) = &result {
            validate_offer(candidate, ctx.current_version)?;
            let notes = candidate.offer.notes.as_deref().unwrap_or_default();
            *self.notes.lock().unwrap() = notes.chars().take(8000).collect();
        }
        Ok(result)
    }
}

pub(crate) struct Release {
    platform: MacPlatform,
    feed: Arc<ReleaseFeed>,
}

fn config(team: String, dir: &Path) -> UpdaterConfig {
    let mut config = UpdaterConfig::new("BranchQuay", VERSION);
    config.bundle_id = BUNDLE_ID.into();
    config.updates_dir = Some(dir.to_owned());
    config.prewarm = false;
    config.trust.ed25519_public_keys = vec![
        STANDARD
            .decode(include_str!("../update-key.pub").trim())
            .expect("valid public key")
            .try_into()
            .expect("32-byte public key"),
    ];
    config.trust.signature_mode = SignatureMode::Required;
    config.trust.enforce_monotonic_sequence = true;
    config.trust.mac_team = team_policy(team);
    config
}

impl Release {
    pub(crate) fn new() -> Option<Self> {
        if !cfg!(all(target_arch = "aarch64", target_os = "macos")) {
            return None;
        }
        let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
        let bundle = macos::bundle_info(&macos::bundle_root_from_exe(&exe)?).ok()?;
        if bundle.id != BUNDLE_ID
            || bundle.version != VERSION
            || exe != bundle.path.join(EXECUTABLE)
        {
            return None;
        }
        let dir = updates_dir().ok()?;
        let config = config(bundle.team?, &dir);
        macos::verify_bundle(&bundle.path, BUNDLE_ID, &config.trust.mac_team, false).ok()?;
        let feed = Arc::new(ReleaseFeed::new());
        let engine = Arc::new(UpdateEngine::new(
            config.clone(),
            feed.clone(),
            Arc::new(UreqTransport::new()),
            Arc::new(FileUpdateStore::new(dir.join("state.json"))),
        ));
        let mac = MacUpdateConfig {
            require_gatekeeper: Some(true),
            ..Default::default()
        };
        let platform = MacPlatform::with_engine(&exe, config, mac, engine, Arc::new(DefaultHooks))?;
        Some(Self { platform, feed })
    }

    pub(crate) fn previous_error(&self) -> Option<String> {
        self.platform.take_last_error()
    }

    pub(crate) fn check(&self) -> Result<Option<(String, String)>, String> {
        match self.platform.check()? {
            Some(Target::Restart(version)) => {
                Ok(Some((version, self.feed.notes.lock().unwrap().clone())))
            }
            Some(Target::External { .. }) => {
                Err("Move BranchQuay to a writable Applications folder to update.".into())
            }
            Some(Target::Installed(_)) => Err("Restart BranchQuay to finish updating.".into()),
            None => Ok(None),
        }
    }

    pub(crate) fn download(&self, progress: Report<'_>) -> Result<(), String> {
        self.platform.stage(progress)
    }

    pub(crate) fn install(&self) -> Result<(), String> {
        self.platform.install()
    }
}

// Only the signed executable inside our verified staging directory can act as the swap helper.
fn validate_handoff(args: &MacosApplyArgs) -> Result<(), String> {
    let updates = updates_dir()?;
    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|e| e.to_string())?;
    let staged = receipt::read_staged_receipt(&updates).ok_or("Missing staged release")?;
    if args.wait == 0
        || !args.relaunch
        || args.updates != updates
        || args.version != VERSION
        || args.version != staged.version
        || args.sha256 != staged.sha256
        || !staged.matches_channel("stable")
        || args.exe_rel != Path::new(EXECUTABLE)
        || args.dest.canonicalize().ok().as_ref() != Some(&args.dest)
        || args.dest.extension().is_none_or(|ext| ext != "app")
        || staged.ready_dir(&updates).as_ref() != Some(&args.ready_dir)
        || !receipt::is_private_owned_dir(&args.ready_dir)
        || args.ready_dir.parent()
            != Some(receipt::resolve_stage_root(&args.dest, &updates, "branchquay").as_path())
        || args.staged != args.ready_dir.join("unpacked/BranchQuay.app")
        || args.staged.join(EXECUTABLE) != exe
    {
        return Err("Invalid BranchQuay update handoff".into());
    }
    let installed = macos::bundle_info(&args.dest)?;
    if installed.id != BUNDLE_ID || !newer_release(VERSION, &installed.version) {
        return Err("Unexpected installed application".into());
    }
    let policy = team_policy(installed.team.ok_or("Missing developer identity")?);
    macos::verify_bundle(&args.dest, BUNDLE_ID, &policy, false)?;
    macos::verify_bundle(&args.staged, BUNDLE_ID, &policy, true)
}

pub(crate) fn apply() -> Result<(), String> {
    let args = parse_macos_apply_argv(&std::env::args_os().skip(1).collect::<Vec<_>>())
        .ok_or("Invalid update arguments")?;
    validate_handoff(&args)?;
    let opts = macos::SupervisorOptions {
        // MCP sessions use the same executable and must survive the GUI restart.
        excluded_sibling_binaries: vec!["BranchQuay".into()],
        exit_wait_timeout: Duration::from_secs(135),
        first_frame_timeout: Duration::from_secs(60),
        ..Default::default()
    };
    std::process::exit(macos::run_supervisor(&args, &opts, branchquay::home().ok()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune_update::{
        model::{InstallKind, TargetArch, TargetOs, TargetPlatform},
        store::MemoryUpdateStore,
        transport::{HttpRequest, HttpResponse, Transport, TransportError},
    };
    use serde_json::{Value, json};

    const MAC: TargetPlatform = TargetPlatform {
        os: TargetOs::Macos,
        arch: TargetArch::Aarch64,
        install: InstallKind::MacosApp,
    };

    struct Manifest(Value);

    impl Transport for Manifest {
        fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            assert_eq!(
                request.url,
                "https://github.com/eyedroot/BranchQuay/releases/latest/download/latest.json"
            );
            assert!(
                !request
                    .headers
                    .iter()
                    .any(|(key, _)| key.eq_ignore_ascii_case("authorization"))
            );
            Ok(HttpResponse {
                status: 200,
                headers: vec![],
                body: Box::new(std::io::Cursor::new(self.0.to_string().into_bytes())),
            })
        }
    }

    fn manifest() -> Value {
        json!({
            "schema":1, "app":"branchquay", "artifact":"desktop", "channel":"stable", "sequence":12,
            "release":{"version":"1.1.0","rollout_percent":100,"notes":"Release notes",
                "targets":{"darwin-aarch64":{
                    "url":"https://github.com/eyedroot/BranchQuay/releases/download/v1.1.0/BranchQuay_1.1.0_aarch64.zip",
                    "size":12, "sha256":"68e89f8b2074e2627d62bee3a2b694e281432ef909eb7a5505f07bbffd917cbf",
                    "signature":"mdwJEcp6AyqWBc6gi4p6Wba0htA1NW+2vy19zCXdV7hwHzI1KUMo75KFyfCO+0in1CyS48HfebP4MV2twZZEBQ=="
                }}
            }
        })
    }

    fn check(body: Value, current: &str, fixture_key: bool) -> Result<FeedOutcome, UpdateError> {
        let mut config = config("TEAM".into(), Path::new("updates"));
        config.current_version = current.into();
        if fixture_key {
            // This public key belongs only to the signed 12-byte test fixture.
            config.trust.ed25519_public_keys = vec![
                STANDARD
                    .decode("8TzfSfmeoiMXRVdntn76Bm1zRrB2YQ2/s7cDUtMbwvQ=")
                    .unwrap()
                    .try_into()
                    .unwrap(),
            ];
        }
        let feed = Arc::new(ReleaseFeed::new());
        let engine = UpdateEngine::new(
            config,
            feed,
            Arc::new(Manifest(body)),
            Arc::new(MemoryUpdateStore::new(Default::default())),
        );
        engine.check_feed_required(MAC, &[])
    }

    #[test]
    fn only_offers_a_newer_signed_stable_release() {
        assert!(matches!(
            check(manifest(), "1.0.9", true),
            Ok(FeedOutcome::Available(_))
        ));
        for current in ["1.1.0", "1.2.0"] {
            assert_eq!(
                check(manifest(), current, true).unwrap(),
                FeedOutcome::UpToDate
            );
        }
        assert!(check(manifest(), "1.0.9", false).is_err());
        for invalid in ["1.1.0-beta.2", "01.1.0", "foo", "1.1", "1.0.9", "1.0.0"] {
            assert!(!newer_release(invalid, "1.0.9"));
        }
    }

    #[test]
    fn rejects_missing_signatures_and_changes_to_target_identity_or_payload() {
        for (path, value) in [
            ("/release/targets/darwin-aarch64/signature", Value::Null),
            ("/release/targets/darwin-aarch64/size", json!(13)),
            (
                "/release/targets/darwin-aarch64/url",
                json!("https://example.com/other.zip"),
            ),
            ("/app", json!("other")),
            ("/artifact", json!("cli")),
            ("/channel", json!("beta")),
            ("/sequence", json!(11)),
            ("/release/version", json!("2.0.0")),
        ] {
            let mut body = manifest();
            *body.pointer_mut(path).unwrap() = value;
            assert!(check(body, "1.0.9", true).is_err(), "{path}");
        }
    }

    #[test]
    #[ignore = "requires the packaged and signed local release"]
    fn packaged_release_matches_embedded_public_key() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/release-assets")
            .join(VERSION)
            .join("latest.json");
        let body = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let FeedOutcome::Available(candidate) = check(body, "0.0.0", false).unwrap() else {
            panic!("No release")
        };
        assert_eq!(candidate.offer.version, VERSION);
    }
}
