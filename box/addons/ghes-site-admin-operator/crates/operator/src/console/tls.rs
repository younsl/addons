//! TLS for the console: TLS 1.3 only, on the aws-lc-rs provider, which
//! offers the X25519MLKEM768 hybrid post-quantum key exchange first and falls
//! back to X25519 for clients without it. The certificate is read again when
//! its file changes, so a renewed Secret applies without a restart.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{ServerConfig, version};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tracing::{debug, info, warn};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const ACCEPT_BACKOFF: Duration = Duration::from_secs(1);
const PENDING_CONNECTIONS: usize = 64;

#[derive(Clone, Debug)]
pub struct Paths {
    pub cert: PathBuf,
    pub key: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("read {path}: {source}")]
    Read {
        path: PathBuf,
        source: rustls::pki_types::pem::Error,
    },
    #[error("{0} holds no certificate")]
    NoCertificate(PathBuf),
    #[error("console certificate and key: {0}")]
    Key(#[from] rustls::Error),
}

fn read_error(path: &std::path::Path) -> impl Fn(rustls::pki_types::pem::Error) -> Error + '_ {
    move |source| Error::Read {
        path: path.to_path_buf(),
        source,
    }
}

fn load(paths: &Paths, provider: &CryptoProvider) -> Result<Arc<CertifiedKey>, Error> {
    let certs = CertificateDer::pem_file_iter(&paths.cert)
        .map_err(read_error(&paths.cert))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(read_error(&paths.cert))?;
    if certs.is_empty() {
        return Err(Error::NoCertificate(paths.cert.clone()));
    }
    let key = PrivateKeyDer::from_pem_file(&paths.key).map_err(read_error(&paths.key))?;
    Ok(Arc::new(CertifiedKey::from_der(certs, key, provider)?))
}

fn modified(paths: &Paths) -> Option<SystemTime> {
    std::fs::metadata(&paths.cert)
        .and_then(|m| m.modified())
        .ok()
}

struct Reloading {
    paths: Paths,
    provider: Arc<CryptoProvider>,
    current: Mutex<(Option<SystemTime>, Arc<CertifiedKey>)>,
}

impl fmt::Debug for Reloading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reloading")
            .field("paths", &self.paths)
            .finish_non_exhaustive()
    }
}

impl ResolvesServerCert for Reloading {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let seen = modified(&self.paths);
        if seen.is_some() && seen != current.0 {
            match load(&self.paths, &self.provider) {
                Ok(key) => {
                    *current = (seen, key);
                    info!(cert = %self.paths.cert.display(), "Reloaded the console certificate");
                }
                Err(e) => warn!("Keeping the previous console certificate, {e}"),
            }
        }
        Some(current.1.clone())
    }
}

/// Fails when the certificate or key cannot be read, so a broken Secret stops
/// the operator at startup instead of serving no console.
pub fn config(paths: Paths) -> Result<Arc<ServerConfig>, Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let key = load(&paths, &provider)?;
    let resolver = Reloading {
        current: Mutex::new((modified(&paths), key)),
        paths,
        provider: provider.clone(),
    };
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&version::TLS13])?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(resolver));
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// Accepts TCP connections and hands over those that finished the handshake.
/// Handshakes run on their own tasks, so a slow client holds up no one else.
pub struct Listener {
    connections: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
    addr: SocketAddr,
}

pub fn listen(tcp: TcpListener, config: Arc<ServerConfig>) -> io::Result<Listener> {
    let addr = tcp.local_addr()?;
    let (tx, connections) = mpsc::channel(PENDING_CONNECTIONS);
    let acceptor = TlsAcceptor::from(config);
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                () = tx.closed() => break,
                accepted = tcp.accept() => accepted,
            };
            let (stream, peer) = match accepted {
                Ok(connection) => connection,
                Err(e) => {
                    warn!("Console accept failed, {e}");
                    tokio::time::sleep(ACCEPT_BACKOFF).await;
                    continue;
                }
            };
            let acceptor = acceptor.clone();
            let tx = tx.clone();
            tokio::spawn(async move {
                match tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await {
                    Ok(Ok(tls)) => {
                        let _ = tx.send((tls, peer)).await;
                    }
                    Ok(Err(e)) => debug!(%peer, "Console TLS handshake failed, {e}"),
                    Err(_) => debug!(%peer, "Console TLS handshake timed out"),
                }
            });
        }
    });
    Ok(Listener { connections, addr })
}

impl axum::serve::Listener for Listener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.connections.recv().await {
            Some(connection) => connection,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(self.addr)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use axum::Router;
    use axum::routing::get;
    use rustls::pki_types::ServerName;
    use rustls::{ClientConfig, NamedGroup, ProtocolVersion, RootCertStore};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio_rustls::TlsConnector;

    use super::*;

    struct Issued {
        cert: String,
        der: CertificateDer<'static>,
        key: String,
    }

    fn issue() -> Issued {
        let c = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        Issued {
            cert: c.cert.pem(),
            der: c.cert.der().clone(),
            key: c.signing_key.serialize_pem(),
        }
    }

    fn write(dir: &std::path::Path, issued: &Issued) -> Paths {
        let paths = Paths {
            cert: dir.join("tls.crt"),
            key: dir.join("tls.key"),
        };
        std::fs::write(&paths.cert, &issued.cert).unwrap();
        std::fs::write(&paths.key, &issued.key).unwrap();
        paths
    }

    fn client(
        roots: &[&CertificateDer<'static>],
        groups: Option<Vec<&'static dyn rustls::crypto::SupportedKxGroup>>,
    ) -> TlsConnector {
        let mut provider = rustls::crypto::aws_lc_rs::default_provider();
        if let Some(groups) = groups {
            provider.kx_groups = groups;
        }
        let mut store = RootCertStore::empty();
        for root in roots {
            store.add((*root).clone()).unwrap();
        }
        let config = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(store)
            .with_no_client_auth();
        TlsConnector::from(Arc::new(config))
    }

    async fn serve(paths: Paths) -> SocketAddr {
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let listener = listen(tcp, config(paths).unwrap()).unwrap();
        let addr = axum::serve::Listener::local_addr(&listener).unwrap();
        let app = Router::new().route("/", get(|| async { "console" }));
        tokio::spawn(async move { axum::serve(listener, app).await });
        addr
    }

    /// The group, the protocol, the peer certificate, and the response.
    async fn fetch(
        connector: &TlsConnector,
        addr: SocketAddr,
    ) -> (NamedGroup, ProtocolVersion, CertificateDer<'static>, String) {
        let tcp = TcpStream::connect(addr).await.unwrap();
        let mut tls = connector
            .connect(ServerName::try_from("localhost").unwrap(), tcp)
            .await
            .unwrap();
        let (_, conn) = tls.get_ref();
        let group = conn.negotiated_key_exchange_group().unwrap().name();
        let protocol = conn.protocol_version().unwrap();
        let peer = conn.peer_certificates().unwrap()[0].clone().into_owned();
        tls.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut body = String::new();
        tls.read_to_string(&mut body).await.unwrap();
        (group, protocol, peer, body)
    }

    #[tokio::test]
    async fn prefers_the_post_quantum_hybrid_and_falls_back_to_x25519() {
        crate::install_crypto_provider();
        let dir = tempfile::tempdir().unwrap();
        let issued = issue();
        let addr = serve(write(dir.path(), &issued)).await;

        let (group, protocol, _, body) = fetch(&client(&[&issued.der], None), addr).await;
        assert_eq!(group, NamedGroup::X25519MLKEM768);
        assert_eq!(protocol, ProtocolVersion::TLSv1_3);
        assert!(body.starts_with("HTTP/1.1 200"), "{body}");
        assert!(body.ends_with("console"), "{body}");

        let classic = client(
            &[&issued.der],
            Some(vec![rustls::crypto::aws_lc_rs::kx_group::X25519]),
        );
        assert_eq!(fetch(&classic, addr).await.0, NamedGroup::X25519);
    }

    #[tokio::test]
    async fn a_renewed_certificate_applies_without_a_restart() {
        crate::install_crypto_provider();
        let dir = tempfile::tempdir().unwrap();
        let first = issue();
        let paths = write(dir.path(), &first);
        let addr = serve(paths.clone()).await;
        let second = issue();
        // A fresh client each time, so no resumed session skips the certificate.
        let connector = || client(&[&first.der, &second.der], None);
        assert_eq!(fetch(&connector(), addr).await.2, first.der);

        write(dir.path(), &second);
        File::options()
            .write(true)
            .open(&paths.cert)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(60))
            .unwrap();
        assert_eq!(fetch(&connector(), addr).await.2, second.der);

        std::fs::write(&paths.key, "not a key").unwrap();
        File::options()
            .write(true)
            .open(&paths.cert)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(120))
            .unwrap();
        assert_eq!(fetch(&connector(), addr).await.2, second.der);
    }

    #[test]
    fn a_missing_or_empty_certificate_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            cert: dir.path().join("tls.crt"),
            key: dir.path().join("tls.key"),
        };
        assert!(matches!(config(paths.clone()), Err(Error::Read { .. })));
        std::fs::write(&paths.cert, "").unwrap();
        std::fs::write(&paths.key, issue().key).unwrap();
        assert!(matches!(config(paths), Err(Error::NoCertificate(_))));
    }
}
