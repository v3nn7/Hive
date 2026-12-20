// SPDX-License-Identifier: MPL-2.0
//! QUIC transport (`quinn` + `rcgen`) with TLS 1.3 ephemeral self-signed certs,
//! SHA-256 fingerprint verification, multiplexed streams, unreliable datagrams,
//! and exponential backoff reconnect timing.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use quinn::{ClientConfig, Endpoint, ServerConfig, TransportConfig};
use rcgen::generate_simple_self_signed;
use rustls::DigitallySignedStruct;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use sha2::{Digest, Sha256};

/// Generates an ephemeral TLS 1.3 self-signed certificate and its SHA-256 hex fingerprint.
pub fn generate_self_signed_cert(
    subject_alt_name: &str,
) -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>, String)> {
    let certified = generate_simple_self_signed(vec![subject_alt_name.to_string()])
        .context("failed to generate self-signed TLS certificate")?;
    let cert_der = certified.cert.der().clone();
    let key_der = PrivatePkcs8KeyDer::from(certified.signing_key.serialize_der());
    let fingerprint = sha256_hex(cert_der.as_ref());
    Ok((cert_der, PrivateKeyDer::Pkcs8(key_der), fingerprint))
}

/// Computes lowercase SHA-256 hex digest of raw bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Builds a `quinn` server endpoint bound to `bind_addr` with an ephemeral cert.
pub fn create_server_endpoint(bind_addr: SocketAddr) -> Result<(Endpoint, String)> {
    let (cert, key, fingerprint) = generate_self_signed_cert("hive-collab.local")?;
    let mut server_config = ServerConfig::with_single_cert(vec![cert], key)
        .context("failed to configure QUIC server TLS")?;
    let mut transport = TransportConfig::default();
    transport.max_idle_timeout(Some(Duration::from_secs(30).try_into()?));
    transport.keep_alive_interval(Some(Duration::from_secs(5)));
    server_config.transport_config(Arc::new(transport));

    let endpoint =
        Endpoint::server(server_config, bind_addr).context("failed to bind QUIC server endpoint")?;
    Ok((endpoint, fingerprint))
}

/// Builds a `quinn` client endpoint verifying an optional expected SHA-256 cert fingerprint.
pub fn create_client_endpoint(expected_fingerprint: Option<String>) -> Result<Endpoint> {
    let crypto = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(FingerprintVerifier {
            expected: expected_fingerprint.filter(|s| !s.is_empty()),
        }))
        .with_no_client_auth();
    let quic_crypto = quinn::crypto::rustls::QuicClientConfig::try_from(crypto)
        .context("failed to construct QUIC client TLS config")?;
    let mut client_config = ClientConfig::new(Arc::new(quic_crypto));
    let mut transport = TransportConfig::default();
    transport.max_idle_timeout(Some(Duration::from_secs(30).try_into()?));
    transport.keep_alive_interval(Some(Duration::from_secs(5)));
    client_config.transport_config(Arc::new(transport));

    let mut endpoint =
        Endpoint::client("0.0.0.0:0".parse().expect("valid ephemeral bind addr"))
            .context("failed to create QUIC client endpoint")?;
    endpoint.set_default_client_config(client_config);
    Ok(endpoint)
}

/// Exponential backoff delay for transparent reconnects after brief Wi-Fi drops.
pub fn reconnect_backoff(attempt: u32) -> Duration {
    let ms = 250u64.saturating_mul(1u64 << attempt.min(6));
    Duration::from_millis(ms.min(15_000))
}

#[derive(Debug)]
struct FingerprintVerifier {
    expected: Option<String>,
}

impl ServerCertVerifier for FingerprintVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if let Some(expected) = &self.expected {
            let actual = sha256_hex(end_entity.as_ref());
            if actual != *expected {
                return Err(rustls::Error::General(
                    "TLS certificate fingerprint mismatch during Hive LAN pairing".to_string(),
                ));
            }
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}
