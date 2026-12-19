use crate::Project;
use anyhow::Result;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use std::{
    fs,
    path::Path,
    sync::{Arc, RwLock},
};
use tokio_rustls::{
    rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig},
    TlsAcceptor,
};

#[derive(Clone)]
pub struct Certificates {
    issuer: Arc<Issuer<'static, KeyPair>>,
    acceptor: Arc<RwLock<Option<TlsAcceptor>>>,
}
impl Certificates {
    pub fn open(dir: &Path) -> Result<Self> {
        let key = dir.join("ca.key");
        let cert = dir.join("ca.pem");
        if !key.exists() && !cert.exists() {
            let pair = KeyPair::generate()?;
            let mut params = CertificateParams::default();
            params
                .distinguished_name
                .push(DnType::CommonName, "BranchQuay local development");
            params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
            params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
            let ca = params.self_signed(&pair)?;
            use std::io::Write;
            let mut f = tempfile::NamedTempFile::new_in(dir)?;
            f.write_all(pair.serialize_pem().as_bytes())?;
            f.persist_noclobber(&key)?;
            fs::write(&cert, ca.pem())?;
        }
        let issuer = Issuer::from_ca_cert_pem(
            &fs::read_to_string(cert)?,
            KeyPair::from_pem(&fs::read_to_string(key)?)?,
        )?;
        Ok(Self {
            issuer: Arc::new(issuer),
            acceptor: Default::default(),
        })
    }
    pub fn update(&self, projects: &[Project]) -> Result<()> {
        let pair = KeyPair::generate()?;
        let mut names = vec!["localhost".to_owned()];
        names.extend(projects.iter().map(|p| p.domain.clone()));
        let mut params = CertificateParams::new(names)?;
        params
            .distinguished_name
            .push(DnType::CommonName, "BranchQuay");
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
        *self.acceptor.write().unwrap() = Some(TlsAcceptor::from(Arc::new(cfg)));
        Ok(())
    }
    pub fn acceptor(&self) -> TlsAcceptor {
        self.acceptor.read().unwrap().as_ref().unwrap().clone()
    }
}
