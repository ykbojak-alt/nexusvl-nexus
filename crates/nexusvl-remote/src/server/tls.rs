//! TLS. 
//!
//! ""(rcgen, ECDSA P-256), DER `<>/remote/cert.der`, `key.der`(0600). 
//! Use this one certificate forever afterwards: phones pin to its fingerprint; swapping the certificate makes every phone pair again.
//! TLS (10 ), ; axum. 

use super::store::{private_dir, write_private};
use crate::proto;
use anyhow::{Context, Result};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;

fn cert_files(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    (dir.join("cert.der"), dir.join("key.der"))
}

/// Read the certificate and private key, generating them if absent
fn load_or_make(dir: &Path) -> Result<(Vec<u8>, Vec<u8>)> {
    let (c, k) = cert_files(dir);
    if let (Ok(cert), Ok(key)) = (std::fs::read(&c), std::fs::read(&k)) {
        if !cert.is_empty() && !key.is_empty() {
            return Ok((cert, key));
        }
    }
    private_dir(dir)?;
 let ck = rcgen::generate_simple_self_signed(vec!["nexusvl.local".to_string()]).context("")?;
    let cert = ck.cert.der().to_vec();
    let key = ck.signing_key.serialize_der();
    // Write the private key then the certificate: the bad state of a certificate without a private key never appears (both must be present above to be used)
    write_private(&k, &key)?;
    write_private(&c, &cert)?;
 tracing::info!(": {}", proto::fingerprint(&cert));
    Ok((cert, key))
}

/// Certificate fingerprint (generate the certificate first if there's none)
pub fn fingerprint_of(dir: &Path) -> Result<String> {
    Ok(proto::fingerprint(&load_or_make(dir)?.0))
}

/// TLS 
pub fn load_or_create(dir: &Path) -> Result<(Arc<rustls::ServerConfig>, String)> {
    let (cert, key) = load_or_make(dir)?;
    let fp = proto::fingerprint(&cert);
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(cert)], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key)))?;
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok((Arc::new(cfg), fp))
}

/// `axum::serve` : TCP , , 
pub struct Listener {
    rx: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
    addr: SocketAddr,
}

impl Listener {
    pub fn spawn(tcp: TcpListener, config: Arc<rustls::ServerConfig>, cancel: CancellationToken) -> Listener {
 let addr = tcp.local_addr().expect("");
        let (tx, rx) = mpsc::channel(64);
        let acceptor = TlsAcceptor::from(config);
        tokio::spawn(async move {
            loop {
                let (sock, peer) = tokio::select! {
                    _ = cancel.cancelled() => break,
                    r = tcp.accept() => match r {
                        Ok(x) => x,
                        Err(e) => {
                            // Temporary errors like a used-up file handle: pause a bit and retry
 tracing::debug!(": {e}");
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        }
                    },
                };
                let _ = sock.set_nodelay(true);
                let (acc, tx, c) = (acceptor.clone(), tx.clone(), cancel.clone());
                tokio::spawn(async move {
                    tokio::select! {
                        _ = c.cancelled() => {}
                        r = tokio::time::timeout(Duration::from_secs(10), acc.accept(sock)) => match r {
                            Ok(Ok(s)) => {
                                let _ = tx.send((s, peer)).await;
                            }
 Ok(Err(e)) => tracing::debug!("{peer} TLS : {e}"),
 Err(_) => tracing::debug!("{peer} TLS "),
                        }
                    }
                });
            }
 // TcpListener , 
        });
        Listener { rx, addr }
    }
}

impl axum::serve::Listener for Listener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.rx.recv().await {
            Some(x) => x,
 // (): , , axum 
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.addr)
    }
}

#[allow(dead_code)]
pub fn key_file_mode(dir: &Path) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        return std::fs::metadata(cert_files(dir).1).ok().map(|m| m.permissions().mode() & 0o777);
    }
    #[cfg(not(unix))]
 let _ = dir; // Windows Unix , 
    #[allow(unreachable_code)]
    None
}
