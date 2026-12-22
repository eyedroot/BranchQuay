use super::{Action, Failure, Report};
use branchquay::CertificateInfo;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};
use tokio::process::Command;

struct Keychain {
    security: PathBuf,
    login: PathBuf,
}

fn secure_profile(dir: &Path) -> bool {
    let uid = rustix::process::geteuid().as_raw();
    let owned = |m: &fs::Metadata| m.uid() == uid && m.mode() & 0o022 == 0;
    dir.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && owned(&m))
        && ["ca.pem", "ca.key"].into_iter().all(|name| {
            dir.join(name).symlink_metadata().is_ok_and(|m| {
                m.is_file()
                    && owned(&m)
                    && m.nlink() == 1
                    && (name != "ca.key" || m.mode() & 0o077 == 0)
            })
        })
}

fn contains(output: &[u8], fingerprint: &str) -> bool {
    String::from_utf8_lossy(output).lines().any(|line| {
        line.strip_prefix("SHA-256 hash:")
            .is_some_and(|hash| hash.trim().eq_ignore_ascii_case(fingerprint))
    })
}

pub(super) async fn manage(info: CertificateInfo, action: Action) -> Result<Report, Failure> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(Failure::Keychain)?;
    let login = ["login.keychain-db", "login.keychain"]
        .into_iter()
        .map(|name| home.join("Library/Keychains").join(name))
        .find(|path| path.is_file())
        .ok_or(Failure::Keychain)?;
    let chain = Keychain {
        security: "/usr/bin/security".into(),
        login,
    };
    let profile = branchquay::home().map_err(|_| Failure::Profile)?;
    chain.apply(&info, action, &profile).await
}

impl Keychain {
    fn command(&self, op: &str) -> Command {
        let mut cmd = Command::new(&self.security);
        cmd.arg(op).stdin(Stdio::null()).kill_on_drop(true);
        cmd
    }

    async fn run(cmd: &mut Command, interactive: bool) -> Result<Output, Failure> {
        let limit = Duration::from_secs(if interactive { 180 } else { 10 });
        tokio::time::timeout(limit, cmd.output())
            .await
            .map_err(|_| Failure::Timeout)?
            .map_err(|_| Failure::Keychain)
    }

    async fn installed(&self, fingerprint: &str) -> Result<bool, Failure> {
        let result = Self::run(
            self.command("find-certificate")
                .args(["-a", "-Z", "-c", branchquay::CA_NAME])
                .arg(&self.login),
            false,
        )
        .await?;
        if !result.status.success() {
            return Err(Failure::Keychain);
        }
        Ok(contains(&result.stdout, fingerprint))
    }

    async fn verifies(&self, leaf: &Path, root: Option<&Path>) -> Result<bool, Failure> {
        let mut cmd = self.command("verify-cert");
        cmd.args(["-L", "-p", "ssl", "-n", "localhost", "-c"])
            .arg(leaf);
        if let Some(ca) = root {
            cmd.args(["-N", "-r"]).arg(ca);
        }
        Ok(Self::run(&mut cmd, false).await?.status.success())
    }

    async fn apply(
        &self,
        info: &CertificateInfo,
        action: Action,
        profile: &Path,
    ) -> Result<Report, Failure> {
        // Use only the public certificates from the running listener, never a caller-supplied path.
        let dir = tempfile::tempdir().map_err(|_| Failure::Temporary)?;
        let leaf = dir.path().join("site.der");
        let ca = dir.path().join("ca.der");
        fs::write(&leaf, &info.leaf_der).map_err(|_| Failure::Temporary)?;
        fs::write(&ca, &info.ca_der).map_err(|_| Failure::Temporary)?;
        let fingerprint = &info.fingerprint;
        let mut installed = self.installed(fingerprint).await?;
        let mut trusted = self.verifies(&leaf, None).await?;
        let valid = self.verifies(&leaf, Some(&ca)).await?;
        let safe = secure_profile(profile);
        let mut change = match action {
            Action::Trust if !trusted => {
                if !valid {
                    return Err(Failure::Invalid);
                }
                if !safe {
                    return Err(Failure::Profile);
                }
                let mut cmd = self.command("add-trusted-cert");
                cmd.args(["-r", "trustRoot", "-p", "ssl", "-k"])
                    .arg(&self.login)
                    .arg(&ca);
                Some(cmd)
            }
            Action::Remove if installed => {
                let mut cmd = self.command("delete-certificate");
                cmd.args(["-t", "-Z", fingerprint]).arg(&self.login);
                Some(cmd)
            }
            _ => None,
        };
        let mut issue = None;
        if let Some(cmd) = change.as_mut() {
            let result = Self::run(cmd, true).await?;
            installed = self.installed(fingerprint).await?;
            trusted = self.verifies(&leaf, None).await?;
            if !result.status.success() {
                issue = Some(Failure::Approval);
            } else if action == Action::Trust && !(trusted && installed)
                || action == Action::Remove && installed
            {
                issue = Some(Failure::Unconfirmed);
            }
        }
        Ok(Report {
            fingerprint: fingerprint.clone(),
            expires_at: info.expires_at,
            ca_expires_at: info.ca_expires_at,
            installed,
            trusted,
            valid,
            safe,
            issue,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use tempfile::TempDir;

    fn fixture() -> (TempDir, Keychain, CertificateInfo) {
        let dir = tempfile::tempdir().unwrap();
        let security = dir.path().join("security");
        let login = dir.path().join("login.keychain-db");
        let info = CertificateInfo {
            ca_der: b"public_ca".as_slice().into(),
            leaf_der: b"site".as_slice().into(),
            fingerprint: "AB".repeat(32),
            expires_at: 2_000_000_000,
            ca_expires_at: 3_000_000_000,
        };
        fs::write(dir.path().join("fingerprint"), &info.fingerprint).unwrap();
        fs::write(dir.path().join("ca.pem"), "public_ca").unwrap();
        tempfile::NamedTempFile::new_in(dir.path())
            .unwrap()
            .persist(dir.path().join("ca.key"))
            .unwrap();
        fs::write(&security, r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
hash=$(cat fingerprint)
case "$1" in
  find-certificate)
    echo "SHA-256 hash: 0123456789"
    if test -e installed; then echo "SHA-256 hash: $hash"; fi ;;
  verify-cert)
    test "$2 $3 $4 $5 $6 $7" = "-L -p ssl -n localhost -c" && test "$(cat "$8")" = site || exit 2
    if [ "$#" = 11 ]; then
        test "$9 ${10}" = "-N -r" && test "$(cat "${11}")" = public_ca && test ! -e invalid
    else
        test -e trusted
    fi ;;
  add-trusted-cert)
    test "$#" = 8 && test "$2 $3 $4 $5 $6" = "-r trustRoot -p ssl -k" && test "$7" = "$PWD/login.keychain-db" && test "$(cat "$8")" = public_ca || exit 2
    echo install >> changes
    test ! -e denied || exit 1
    touch installed
    if test ! -e partial; then touch trusted; fi ;;
  delete-certificate)
    test "$#" = 5 && test "$2 $3 $4" = "-t -Z $hash" && test "$5" = "$PWD/login.keychain-db" || exit 2
    echo remove >> changes
    rm -f installed trusted ;;
  *) exit 2 ;;
esac
"#).unwrap();
        fs::set_permissions(&security, fs::Permissions::from_mode(0o700)).unwrap();
        (dir, Keychain { security, login }, info)
    }

    #[tokio::test]
    async fn install_and_removal_are_scoped_to_the_login_certificate() {
        let (dir, keychain, info) = fixture();
        let apply = |action| keychain.apply(&info, action, dir.path());
        let before = apply(Action::Check).await.unwrap();
        assert!(!before.trusted && !before.installed && before.safe && before.valid);
        apply(Action::Remove).await.unwrap();
        assert!(!dir.path().join("changes").exists());
        let installed = apply(Action::Trust).await.unwrap();
        assert!(installed.trusted && installed.installed && installed.issue.is_none());
        apply(Action::Trust).await.unwrap();
        let removed = apply(Action::Remove).await.unwrap();
        assert!(!removed.trusted && !removed.installed && removed.issue.is_none());
        assert_eq!(
            fs::read_to_string(dir.path().join("changes")).unwrap(),
            "install\nremove\n"
        );
        assert!(dir.path().join("ca.key").is_file());
    }

    #[tokio::test]
    async fn failed_approval_and_incomplete_trust_are_reported() {
        let (dir, keychain, info) = fixture();
        let apply = || keychain.apply(&info, Action::Trust, dir.path());
        let denied = dir.path().join("denied");
        fs::write(&denied, "").unwrap();
        let rejected = apply().await.unwrap();
        assert!(!rejected.trusted && rejected.issue == Some(Failure::Approval));
        fs::remove_file(denied).unwrap();
        fs::write(dir.path().join("partial"), "").unwrap();
        let partial = apply().await.unwrap();
        assert!(
            partial.installed && !partial.trusted && partial.issue == Some(Failure::Unconfirmed)
        );
    }

    #[tokio::test]
    async fn invalid_chain_or_symlink_cannot_grant_trust() {
        let (dir, keychain, info) = fixture();
        let apply = || keychain.apply(&info, Action::Trust, dir.path());
        let invalid = dir.path().join("invalid");
        fs::write(&invalid, "").unwrap();
        assert_eq!(apply().await.unwrap_err(), Failure::Invalid);
        fs::remove_file(invalid).unwrap();
        let key = dir.path().join("ca.key");
        fs::rename(&key, dir.path().join("other")).unwrap();
        symlink("other", key).unwrap();
        assert_eq!(apply().await.unwrap_err(), Failure::Profile);
        assert!(!dir.path().join("changes").exists());
    }
}
