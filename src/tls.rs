use crate::Project;
use anyhow::{anyhow, ensure, Result};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, PublicKeyData,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    sync::{Arc, RwLock},
};
use tokio_rustls::{
    rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig},
    TlsAcceptor,
};
use x509_parser::prelude::parse_x509_certificate;

pub const CA_NAME: &str = "BranchQuay local development";

#[derive(Clone)]
pub struct CertificateInfo {
    pub ca_der: Arc<[u8]>,
    pub leaf_der: Arc<[u8]>,
    pub fingerprint: String,
    pub expires_at: i64,
    pub ca_expires_at: i64,
}

#[derive(Clone)]
struct Snapshot {
    acceptor: TlsAcceptor,
    info: CertificateInfo,
}

#[derive(Clone)]
pub struct Certificates {
    issuer: Arc<Issuer<'static, KeyPair>>,
    snapshot: Arc<RwLock<Option<Snapshot>>>,
    ca_der: Arc<[u8]>,
    fingerprint: String,
    ca_expires_at: i64,
}
impl Certificates {
    pub fn open(dir: &Path) -> Result<Self> {
        let key = dir.join("ca.key");
        let cert = dir.join("ca.pem");
        if !key.exists() && !cert.exists() {
            let pair = KeyPair::generate()?;
            let mut params = CertificateParams::default();
            params.distinguished_name.push(DnType::CommonName, CA_NAME);
            params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
            params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
            let ca = params.self_signed(&pair)?;
            use std::io::Write;
            let mut f = tempfile::NamedTempFile::new_in(dir)?;
            f.write_all(pair.serialize_pem().as_bytes())?;
            f.persist_noclobber(&key)?;
            fs::write(&cert, ca.pem())?;
        }
        let pem_text = fs::read_to_string(cert)?;
        let (remaining, pem) = x509_parser::pem::parse_x509_pem(pem_text.as_bytes())
            .map_err(|_| anyhow!("Invalid CA PEM"))?;
        ensure!(
            remaining.iter().all(u8::is_ascii_whitespace) && pem.label == "CERTIFICATE",
            "Expected one CA certificate"
        );
        let (remaining, parsed) =
            parse_x509_certificate(&pem.contents).map_err(|_| anyhow!("Invalid CA certificate"))?;
        ensure!(remaining.is_empty(), "Invalid CA certificate trailing data");
        ensure!(parsed.subject() == parsed.issuer(), "CA is not self-issued");
        ensure!(
            parsed.subject().iter_common_name().count() == 1
                && parsed
                    .subject()
                    .iter_common_name()
                    .next()
                    .and_then(|n| n.as_str().ok())
                    == Some(CA_NAME),
            "Unexpected CA name"
        );
        ensure!(
            parsed
                .basic_constraints()
                .map_err(|_| anyhow!("Invalid CA constraints"))?
                .is_some_and(|c| c.value.ca),
            "Certificate is not a CA"
        );
        ensure!(
            parsed
                .key_usage()
                .map_err(|_| anyhow!("Invalid CA key usage"))?
                .is_some_and(|k| k.value.key_cert_sign()),
            "CA cannot sign certificates"
        );
        parsed
            .verify_signature(None)
            .map_err(|_| anyhow!("Invalid CA signature"))?;
        let pair = KeyPair::from_pem(&fs::read_to_string(key)?)?;
        ensure!(
            pair.subject_public_key_info() == parsed.public_key().raw,
            "CA key does not match certificate"
        );
        let ca_expires_at = parsed.validity().not_after.timestamp();
        let fingerprint = format!("{:X}", Sha256::digest(&pem.contents));
        let ca_der: Arc<[u8]> = pem.contents.into();
        let issuer = Issuer::from_ca_cert_pem(&pem_text, pair)?;
        Ok(Self {
            issuer: Arc::new(issuer),
            snapshot: Default::default(),
            ca_der,
            fingerprint,
            ca_expires_at,
        })
    }
    pub fn info(&self) -> Result<CertificateInfo> {
        self.snapshot
            .read()
            .unwrap()
            .as_ref()
            .map(|s| s.info.clone())
            .ok_or_else(|| anyhow!("Certificate not initialized"))
    }
    pub fn needs_renewal(&self) -> bool {
        let threshold = time::OffsetDateTime::now_utc() + time::Duration::days(7);
        self.snapshot
            .read()
            .unwrap()
            .as_ref()
            .is_none_or(|active| active.info.expires_at <= threshold.unix_timestamp())
    }
    pub fn update(&self, projects: &[Project]) -> Result<()> {
        let pair = KeyPair::generate()?;
        let mut names = vec!["localhost".to_owned()];
        names.extend(projects.iter().map(|p| p.domain.clone()));
        let mut params = CertificateParams::new(names)?;
        params.use_authority_key_identifier_extension = true;
        params
            .distinguished_name
            .push(DnType::CommonName, "BranchQuay");
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.not_before = time::OffsetDateTime::now_utc() - time::Duration::days(1);
        params.not_after = time::OffsetDateTime::now_utc() + time::Duration::days(90);
        let leaf = params.signed_by(&pair, &self.issuer)?;
        let cfg = ServerConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone()],
            PrivatePkcs8KeyDer::from(pair.serialize_der()).into(),
        )?;
        let info = CertificateInfo {
            ca_der: self.ca_der.clone(),
            leaf_der: Arc::from(leaf.der().as_ref()),
            fingerprint: self.fingerprint.clone(),
            expires_at: params.not_after.unix_timestamp(),
            ca_expires_at: self.ca_expires_at,
        };
        *self.snapshot.write().unwrap() = Some(Snapshot {
            acceptor: TlsAcceptor::from(Arc::new(cfg)),
            info,
        });
        Ok(())
    }
    pub fn acceptor(&self) -> TlsAcceptor {
        self.snapshot
            .read()
            .unwrap()
            .as_ref()
            .unwrap()
            .acceptor
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renewal_keeps_ca_and_replaces_leaf() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let tls = Certificates::open(dir.path())?;
        assert!(tls.needs_renewal());
        tls.update(&[])?;
        let first = tls.info()?;
        assert!(!tls.needs_renewal());
        tls.update(&[])?;
        let second = tls.info()?;
        assert_eq!(first.ca_der, second.ca_der);
        assert_eq!(first.fingerprint, second.fingerprint);
        assert_ne!(first.leaf_der, second.leaf_der);
        assert_eq!(first.ca_expires_at, second.ca_expires_at);
        tls.snapshot
            .write()
            .unwrap()
            .as_mut()
            .unwrap()
            .info
            .expires_at =
            (::time::OffsetDateTime::now_utc() + ::time::Duration::days(6)).unix_timestamp();
        assert!(tls.needs_renewal());
        Ok(())
    }

    #[test]
    fn rejects_mismatched_key_and_multiple_certificates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        Certificates::open(dir.path())?;
        let ca = fs::read(dir.path().join("ca.pem"))?;
        fs::write(
            dir.path().join("ca.pem"),
            [ca.as_slice(), ca.as_slice()].concat(),
        )?;
        assert!(Certificates::open(dir.path()).is_err());
        fs::write(dir.path().join("ca.pem"), ca)?;
        assert!(Certificates::open(dir.path()).is_ok());
        fs::write(
            dir.path().join("ca.key"),
            KeyPair::generate()?.serialize_pem(),
        )?;
        assert!(Certificates::open(dir.path()).is_err());
        Ok(())
    }
}
