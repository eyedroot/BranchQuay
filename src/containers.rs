use crate::{engine::Engine, php_image, Project};
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(crate) struct Launch<'a> {
    pub engine: &'a Engine,
    pub closing: &'a AtomicBool,
    pub url: &'a str,
    pub ca: Option<&'a Path>,
    pub env: std::collections::BTreeMap<String, String>,
    pub gateway_ca: Option<std::sync::Arc<[u8]>>,
}

impl Launch<'_> {
    pub fn execute(&self, cmd: &mut Command, log: &Path, task: &str) -> Result<()> {
        ensure!(!self.closing.load(Ordering::Relaxed), "Startup cancelled");
        let output = File::options().create(true).append(true).open(log)?;
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()
            .with_context(|| {
                format!(
                    "Cannot run {task}. Check the Docker CLI and {}",
                    self.engine.name
                )
            })?;
        let until = Instant::now() + Duration::from_secs(1200);
        loop {
            if let Some(exit) = child.try_wait()? {
                ensure!(
                    exit.success(),
                    "{task} failed on {} ({exit}). Check the project log.",
                    self.engine.name
                );
                return Ok(());
            }
            if self.closing.load(Ordering::Relaxed) || Instant::now() >= until {
                let _ = child.kill();
                let _ = child.wait();
                bail!("{task} cancelled or timed out");
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    fn run(&self, cmd: &mut Command, log: &Path, task: &str, cidfile: &Path) -> Result<String> {
        let result = self.execute(cmd, log, task);
        let cid = fs::read_to_string(cidfile).unwrap_or_default();
        let id = cid.trim();
        let created = id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit());
        if let Err(error) = result {
            // The daemon may have created a container even if its CLI failed or was cancelled.
            if created {
                let _ = self.engine.command().args(["rm", "-f", id]).output();
            }
            return Err(error);
        }
        ensure!(created, "Docker did not return a container ID");
        Ok(id.to_owned())
    }

    fn assets(&self, p: &Project, source: &str, log: &Path) -> Result<String> {
        let script = p
            .asset_build
            .as_deref()
            .context("Expected Laravel Mix and a Yarn 1 or npm lockfile")?;
        let dir = log.parent().context("Missing build directory")?;
        let file = dir.join("assets.Dockerfile");
        fs::write(&file, php_image::mix_builder(script)?)?;
        let iid = dir.join("assets-id");
        self.execute(
            self.engine
                .command()
                .current_dir(&p.path)
                .args([
                    "build",
                    "--provenance=false",
                    "--label",
                    "io.branchquay.assets",
                    "--iidfile",
                ])
                .arg(&iid)
                .arg("-f")
                .arg(file)
                .arg("."),
            log,
            "Frontend dependency build",
        )?;
        let id = fs::read_to_string(iid)?;
        let digest = id
            .trim()
            .strip_prefix("sha256:")
            .context("Invalid image digest")?;
        ensure!(
            digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()),
            "Invalid image digest"
        );
        // Manifest IDs can change with build attestations even when every layer is cached.
        let layers = self
            .engine
            .command()
            .args([
                "image",
                "inspect",
                "--format",
                "{{.Architecture}} {{json .RootFS.Layers}}",
                id.trim(),
            ])
            .output()?;
        ensure!(
            layers.status.success() && !layers.stdout.is_empty(),
            "Could not identify asset build layers"
        );
        let digest = format!(
            "{:x}",
            Sha256::new()
                .chain_update(&layers.stdout)
                .chain_update(script.as_bytes())
                .finalize()
        );
        let volume = format!("branchquay-mix-{}-{}", p.id, &digest[..20]);
        let label = format!("io.branchquay.assets={digest}");
        self.execute(
            self.engine
                .command()
                .args(["volume", "create", "--label", &label, &volume]),
            log,
            "Create asset cache",
        )?;
        let check = self
            .engine
            .command()
            .args([
                "volume",
                "inspect",
                "--format",
                r#"{{index .Labels "io.branchquay.assets"}}"#,
                &volume,
            ])
            .output()?;
        ensure!(
            check.status.success() && String::from_utf8_lossy(&check.stdout).trim() == digest,
            "Asset cache ownership mismatch"
        );
        // Bind source to preserve host filename case semantics during module resolution.
        let cidfile = dir.join("builder.cid");
        let mut cmd = self.engine.command();
        let compile = r#"if ! test -e public/.branchquay-ready; then
    "$@"
    test -s public/mix-manifest.json
    touch public/.branchquay-ready
fi"#;
        cmd.args(["run", "--cidfile"]).arg(&cidfile).args([
            "--network",
            "none",
            "--mount",
            &format!("type=volume,src={volume},dst=/build/public"),
            "--mount",
            &format!("type=bind,src={source}/resources,dst=/build/resources,readonly"),
            "-e",
            "NODE_OPTIONS=--openssl-legacy-provider",
            id.trim(),
            "sh",
            "-ec",
            compile,
            "build",
        ]);
        cmd.args(script.split_ascii_whitespace());
        let cid = self.run(&mut cmd, log, "Laravel Mix", &cidfile)?;
        ensure!(
            self.engine
                .command()
                .args(["rm", &cid])
                .output()?
                .status
                .success(),
            "Could not remove the finished asset builder"
        );
        Ok(volume)
    }

    pub fn container(&self, p: &Project, resource: &str, log: &Path, port: u16) -> Result<String> {
        let engine = self.engine;
        let php = matches!(p.runtime.as_str(), "docker-php" | "docker-php-mix");
        let cidfile = log.with_extension("cid");
        let mut run = engine.command();
        if self.gateway_ca.is_some() {
            run.arg("create");
        } else {
            run.args(["run", "-d"]);
        }
        for (key, value) in &self.env {
            run.args(["--env", &format!("{key}={value}")]);
        }
        run.arg("--cidfile").arg(&cidfile).args([
            "--name",
            resource,
            "--label",
            "io.branchquay.project",
            "-p",
            &format!("127.0.0.1:{port}:{}", p.port),
        ]);
        let mut build = engine.command();
        build.args(["build", "--provenance=false"]);
        let dir = log.parent().context("Missing working directory")?;
        let image = if php {
            ensure!(
                p.path.join("artisan").is_file() && p.path.join("public/index.php").is_file(),
                "Expected a Laravel project with artisan and public/index.php"
            );
            ensure!(
                p.path.join("vendor/autoload.php").is_file(),
                "Missing vendor/autoload.php. Install Composer dependencies in this checkout first."
            );
            let input = fs::read_to_string(p.path.join("Dockerfile"))
                .context("Cannot read Laravel Dockerfile")?;
            let info = engine
                .command()
                .args(["info", "--format", "{{.Architecture}}"])
                .output()
                .context("Docker CLI unavailable")?;
            ensure!(
                info.status.success(),
                "Cannot reach {}. Check Settings → Docker.",
                engine.name
            );
            let arch = String::from_utf8_lossy(&info.stdout);
            let text = php_image::derive(&input, matches!(arch.trim(), "arm64" | "aarch64"))?;
            let dockerfile = dir.join("Dockerfile");
            fs::write(&dockerfile, &text)?;
            let key = format!("{:x}", Sha256::digest(text.as_bytes()));
            let image = format!("branchquay/php:{}", &key[..20]);
            build.arg("-f").arg(dockerfile);
            let source = p.path.to_str().context("Expected a UTF-8 project path")?;
            ensure!(
                !source.contains(','),
                "Docker bind paths cannot contain commas"
            );
            if p.runtime == "docker-php-mix" {
                let volume = self.assets(p, source, log)?;
                run.args([
                    "--mount",
                    &format!("type=volume,src={volume},dst=/var/www/html/public,readonly"),
                ]);
            }
            for folder in ["storage", "bootstrap/cache"] {
                let path = p.path.join(folder);
                if path.is_dir() {
                    ensure!(
                        path.canonicalize()? == path,
                        "Laravel writable directories must be inside this checkout"
                    );
                    run.args([
                        "--mount",
                        &format!("type=bind,src={source}/{folder},dst=/var/www/html/{folder}"),
                    ]);
                }
            }
            run.args([
                "--init",
                "--security-opt=no-new-privileges",
                "--mount",
                &format!("type=bind,src={source},dst=/var/www/html,readonly"),
                "-w",
                "/var/www/html",
                "--env",
                "HOME=/tmp",
                "--env",
                &format!("APP_URL={}", self.url),
                "--entrypoint",
                "php",
            ]);
            image
        } else {
            format!("branchquay/site:{}", p.id)
        };
        // BuildKit also checks COPY inputs, which can change independently of the Dockerfile.
        let iid = dir.join("image-id");
        build
            .current_dir(&p.path)
            .args(["--label", "io.branchquay.runtime", "--iidfile"])
            .arg(&iid)
            .args(["-t", &image, "."]);
        self.execute(&mut build, log, "Docker build")?;
        let digest = fs::read_to_string(iid)?;
        if let Some(ca) = &self.gateway_ca {
            crate::gateway::prepare_trust(&mut run, dir, ca)?;
        }
        run.arg(digest.trim());
        if php {
            run.args(p.command.iter().skip(1));
        }
        let id = self.run(&mut run, log, "Docker run", &cidfile)?;
        if self.gateway_ca.is_some() {
            crate::gateway::start_with_trust(self, &id, dir, log).inspect_err(|_| {
                let _ = self.engine.command().args(["rm", "-f", &id]).output();
            })?;
        }
        Ok(id)
    }
}
